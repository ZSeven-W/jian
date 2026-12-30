//! Export a data-only document and a prepared native host into a new DevEco project.
use crate::PackArgs;
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

const MAX_SOURCE: u64 = 16 * 1024 * 1024;
const TEMPLATE: &[&str] = &[
    "hvigorfile.ts",
    "hvigor/hvigor-config.json5",
    "oh-package.json5",
    "AppScope/resources/base/media/jian.png",
    "entry/hvigorfile.ts",
    "entry/build-profile.json5",
    "entry/oh-package.json5",
    "entry/src/main/cpp/types/libjian_pc/index.d.ts",
    "entry/src/main/cpp/types/libjian_pc/oh-package.json5",
    "entry/src/main/ets/desktop/Actions.ets",
    "entry/src/main/ets/desktop/JianDesktop.ets",
    "entry/src/main/ets/desktop/JianTrayAbility.ets",
    "entry/src/main/ets/desktop/QuickBar.ets",
    "entry/src/main/ets/pages/TrayPanel.ets",
    "entry/src/main/ets/entryability/EntryAbility.ets",
    "entry/src/main/ets/pages/Index.ets",
    "entry/src/main/ets/pages/JianWebView.ets",
    "entry/src/main/ets/pages/PcInput.ets",
    "entry/src/main/module.json5",
    "entry/src/main/resources/base/element/color.json",
    "entry/src/main/resources/base/element/string.json",
    "entry/src/main/resources/zh_CN/element/string.json",
    "entry/src/main/resources/base/profile/main_pages.json",
    "entry/libs/arm64-v8a/libjian_pc.so",
    "entry/libs/arm64-v8a/libjian_host_ohos.so",
];

fn bundle_name(s: &str) -> bool {
    (7..=127).contains(&s.len())
        && s.contains('.')
        && s.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

fn prepared_host(path: Option<PathBuf>) -> Result<PathBuf> {
    let root = path
        .or_else(|| std::env::var_os("JIAN_HARMONY_PC_HOST").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("packaging/harmony-pc"));
    let root = root.canonicalize().with_context(|| {
        format!("missing HarmonyOS host {}. Specify --harmony-host or run scripts/build-harmony-pc.sh --native-only", root.display())
    })?;
    for file in TEMPLATE {
        let src = root.join(file);
        ensure!(src.is_file() && src.canonicalize()?.starts_with(&root),
            "missing or invalid host file {file}. Run scripts/build-harmony-pc.sh --native-only first");
        if file.ends_with(".so") {
            use std::io::Read;
            let mut header = [0; 20];
            fs::File::open(src)?.read_exact(&mut header)?;
            ensure!(
                &header[..6] == b"\x7fELF\x02\x01" && header[16..] == [3, 0, 183, 0],
                "expected an ARM64 ELF shared library in {file}"
            );
        }
    }
    Ok(root)
}

fn metadata(root: &Path, name: &str) -> Result<Value> {
    let path = root.join(name);
    ensure!(
        path.canonicalize()?.starts_with(root),
        "host metadata outside project"
    );
    serde_json::from_slice(&fs::read(&path)?).with_context(|| format!("read {}", path.display()))
}

pub fn run(args: PackArgs) -> Result<ExitCode> {
    if args.wasm.is_some() || args.include_fonts || args.include_images || args.aot {
        bail!("harmony-pc accepts self-contained .op documents, without WASM, AOT or external asset flags");
    }
    ensure!(
        fs::metadata(&args.input)?.len() <= MAX_SOURCE,
        "document exceeds 16 MiB"
    );
    let src = fs::read_to_string(&args.input)?;
    let loaded = jian_ops_schema::load_str(&src)
        .with_context(|| format!("parse {}", args.input.display()))?;
    let app = loaded.value.app.as_ref();
    let label = app
        .map(|app| app.name.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Jian UI");
    let bundle = match args.appid {
        Some(name) => {
            ensure!(bundle_name(&name), "invalid HarmonyOS bundle name");
            name
        }
        None => app
            .filter(|app| bundle_name(&app.id))
            .map(|app| app.id.clone())
            .unwrap_or_else(|| {
                format!(
                    "dev.zseven.jian.app{}",
                    &blake3::hash(src.as_bytes()).to_hex()[..12]
                )
            }),
    };
    let root = prepared_host(args.harmony_host)?;
    let mut manifest = metadata(&root, "AppScope/app.json5")?;
    let metadata_app = manifest
        .get_mut("app")
        .and_then(Value::as_object_mut)
        .context("invalid host app manifest")?;
    metadata_app.insert("bundleName".into(), json!(bundle));
    let mut profile = metadata(&root, "build-profile.json5")?;
    // Never carry developer credentials, signing paths or profiles into a generated project.
    let profile_app = profile
        .get_mut("app")
        .and_then(Value::as_object_mut)
        .context("invalid host build profile")?;
    profile_app.insert("signingConfigs".into(), json!([]));
    if let Some(products) = profile_app
        .get_mut("products")
        .and_then(Value::as_array_mut)
    {
        for product in products {
            if let Some(map) = product.as_object_mut() {
                map.remove("signingConfig");
            }
        }
    }
    let out = &args.output;
    fs::create_dir(out)
        .with_context(|| format!("choose a new output directory: {}", out.display()))?;
    for file in TEMPLATE {
        let dest = out.join(file);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::copy(root.join(file), dest)?;
    }
    fs::write(
        out.join("build-profile.json5"),
        serde_json::to_vec_pretty(&profile)?,
    )?;
    fs::write(
        out.join("AppScope/app.json5"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    fs::create_dir_all(out.join("AppScope/resources/base/element"))?;
    fs::write(
        out.join("AppScope/resources/base/element/string.json"),
        serde_json::to_vec_pretty(&json!({"string":[{"name":"app_name","value":label}]}))?,
    )?;
    fs::write(
        out.join("entry/src/main/ets/pages/Launch.ets"),
        "export const STARTUP_DOCUMENT: boolean = true\n",
    )?;
    fs::create_dir_all(out.join("entry/src/main/resources/rawfile"))?;
    fs::write(out.join("entry/src/main/resources/rawfile/main.op"), src)?;
    fs::write(
        out.join(".gitignore"),
        "build/\n.hvigor/\n.idea/\noh_modules/\nlocal.properties\n*.p12\n*.p7b\n*.cer\n",
    )?;
    println!(
        "Jian native HarmonyOS PC project {bundle} written to {}",
        out.display()
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_names() {
        assert!(bundle_name("dev.zseven.app"));
        for bad in [
            "../../path",
            "company",
            "x..test",
            "abc.def-ghi",
            "dev.123app",
        ] {
            assert!(!bundle_name(bad))
        }
    }
}
