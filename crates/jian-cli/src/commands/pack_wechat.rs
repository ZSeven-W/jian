//! `jian pack INPUT OUTPUT_DIR --target wechat [--wasm PATH] [--appid APPID]`
//! — export a validated `.op` document into a ready-to-open WeChat Mini Program
//! directory powered by `WXWebAssembly` + `<canvas type="2d">`.

use crate::PackArgs;
use anyhow::{anyhow, Context, Result};
use std::fs;
use std::path::Path;
use std::process::ExitCode;

const MAX_WX_WASM_BR_BYTES: usize = 614_400; // 600 KiB

const TPL_RUNTIME_JS: &str = include_str!("../templates/wechat/jian-wechat.js");
const TPL_UTF8_JS: &str = include_str!("../templates/wechat/utf8.js");
const TPL_CANVAS2D_JS: &str = include_str!("../templates/wechat/canvas2d.js");
const TPL_WX_SERVICES_JS: &str = include_str!("../templates/wechat/wx-services.js");
const TPL_VIEW_JSON: &str = include_str!("../templates/wechat/jian-view/index.json");
const TPL_VIEW_WXML: &str = include_str!("../templates/wechat/jian-view/index.wxml");
const TPL_VIEW_WXSS: &str = include_str!("../templates/wechat/jian-view/index.wxss");
const TPL_VIEW_JS: &str = include_str!("../templates/wechat/jian-view/index.js");

pub fn run(args: PackArgs) -> Result<ExitCode> {
    let src = fs::read_to_string(&args.input)
        .with_context(|| format!("read {}", args.input.display()))?;
    let loaded = jian_ops_schema::load_str(&src)
        .with_context(|| format!("parse {}", args.input.display()))?;

    let app_name = loaded
        .value
        .app
        .as_ref()
        .map(|a| a.name.clone())
        .or_else(|| {
            args.input
                .file_stem()
                .and_then(|s| s.to_str())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "JianApp".to_owned());
    let app_id = loaded
        .value
        .app
        .as_ref()
        .map(|a| a.id.clone())
        .or(loaded.value.id.clone())
        .unwrap_or_else(|| "jian-wechat-app".to_owned());
    let wx_appid = args.appid.as_deref().unwrap_or("touristappid");

    let out = &args.output;
    for rel in ["lib", "components/jian-view", "pages/index", "wasm"] {
        fs::create_dir_all(out.join(rel))
            .with_context(|| format!("mkdir {}", out.join(rel).display()))?;
    }

    write_file(
        &out.join("project.config.json"),
        &render_project_config(wx_appid, &app_id),
    )?;
    write_file(&out.join("sitemap.json"), TPL_SITEMAP_JSON)?;
    write_file(&out.join("app.json"), &render_app_json(&app_name))?;
    write_file(&out.join("app.js"), TPL_APP_JS)?;
    write_file(&out.join("app.wxss"), TPL_APP_WXSS)?;

    write_file(&out.join("lib/utf8.js"), TPL_UTF8_JS)?;
    write_file(&out.join("lib/canvas2d.js"), TPL_CANVAS2D_JS)?;
    write_file(&out.join("lib/wx-services.js"), TPL_WX_SERVICES_JS)?;
    write_file(&out.join("lib/jian-wechat.js"), TPL_RUNTIME_JS)?;
    write_file(&out.join("components/jian-view/index.json"), TPL_VIEW_JSON)?;
    write_file(&out.join("components/jian-view/index.wxml"), TPL_VIEW_WXML)?;
    write_file(&out.join("components/jian-view/index.wxss"), TPL_VIEW_WXSS)?;
    write_file(&out.join("components/jian-view/index.js"), TPL_VIEW_JS)?;

    write_file(
        &out.join("pages/index/index.json"),
        &render_page_json(&app_name),
    )?;
    write_file(&out.join("pages/index/index.wxml"), TPL_PAGE_WXML)?;
    write_file(&out.join("pages/index/index.wxss"), TPL_PAGE_WXSS)?;
    write_file(&out.join("pages/index/index.js"), TPL_PAGE_JS)?;

    // Pretty/valid JSON embedded directly into CommonJS module so WeChat needs zero JSON-file fetch.
    let parsed_doc: serde_json::Value = serde_json::from_str(&src)
        .with_context(|| format!("decode JSON from {}", args.input.display()))?;
    let op_js = format!(
        "module.exports = {};\n",
        serde_json::to_string_pretty(&parsed_doc)?
    );
    write_file(&out.join("pages/index/app.op.js"), &op_js)?;

    let (wasm_rel, wasm_bytes) = if let Some(wasm_src) = &args.wasm {
        copy_wasm_artifact(wasm_src, &out.join("wasm"))?
    } else {
        write_file(&out.join("wasm/README.txt"), TPL_WASM_README)?;
        (None, None)
    };

    let manifest = serde_json::json!({
        "format": "jian-wechat",
        "version": "0.1.0",
        "app": { "id": app_id, "name": app_name },
        "wxAppId": wx_appid,
        "wasmPath": wasm_rel,
        "wasmBytes": wasm_bytes,
    });
    write_file(
        &out.join("jian-wechat.manifest.json"),
        &format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;

    println!(
        "jian pack (wechat): wrote Mini Program bundle for `{}` -> {}",
        app_name,
        out.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn copy_wasm_artifact(src: &Path, wasm_dir: &Path) -> Result<(Option<String>, Option<usize>)> {
    let bytes = fs::read(src).with_context(|| format!("read --wasm {}", src.display()))?;
    let is_br = src
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".wasm.br") || n.ends_with(".br"));
    if is_br && bytes.len() > MAX_WX_WASM_BR_BYTES {
        return Err(anyhow!(
            "{} is {} bytes, exceeding the 600 KiB ({} bytes) WeChat `.wasm.br` size budget",
            src.display(),
            bytes.len(),
            MAX_WX_WASM_BR_BYTES
        ));
    }
    let file_name = if is_br {
        "jian_host_wechat.wasm.br"
    } else {
        "jian_host_wechat.wasm"
    };
    let dst = wasm_dir.join(file_name);
    fs::write(&dst, &bytes).with_context(|| format!("write {}", dst.display()))?;
    Ok((Some(format!("/wasm/{file_name}")), Some(bytes.len())))
}

fn write_file(path: &Path, contents: &str) -> Result<()> {
    fs::write(path, contents).with_context(|| format!("write {}", path.display()))
}

fn render_project_config(wx_appid: &str, project_name: &str) -> String {
    let cfg = serde_json::json!({
        "description": "Generated by jian pack --target wechat",
        "compileType": "miniprogram",
        "libVersion": "3.5.8",
        "appid": wx_appid,
        "projectname": project_name,
        "setting": {
            "es6": true,
            "enhance": true,
            "postcss": true,
            "minified": true,
            "ignoreUploadUnusedFiles": true
        }
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&cfg).expect("project.config.json serialize")
    )
}

fn render_app_json(title: &str) -> String {
    let doc = serde_json::json!({
        "pages": ["pages/index/index"],
        "window": {
            "backgroundTextStyle": "dark",
            "navigationBarBackgroundColor": "#f8fafc",
            "navigationBarTitleText": title,
            "navigationBarTextStyle": "black"
        },
        "darkmode": true,
        "style": "v2",
        "renderer": "webview",
        "sitemapLocation": "sitemap.json"
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&doc).expect("app.json serialize")
    )
}

fn render_page_json(title: &str) -> String {
    let doc = serde_json::json!({
        "usingComponents": {
            "jian-view": "/components/jian-view/index"
        },
        "navigationBarTitleText": title
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&doc).expect("page.json serialize")
    )
}

const TPL_SITEMAP_JSON: &str = "{\n  \"desc\": \"Generated by jian\",\n  \"rules\": [{ \"action\": \"allow\", \"page\": \"*\" }]\n}\n";
const TPL_APP_JS: &str = "App({\n  onLaunch() {}\n});\n";
const TPL_APP_WXSS: &str =
    "page {\n  width: 100%;\n  height: 100%;\n  background-color: #f8fafc;\n}\n";
const TPL_PAGE_WXML: &str = "<view class=\"page-root\">\n  <jian-view op-source=\"{{opDoc}}\" wasm-path=\"/wasm/jian_host_wechat.wasm.br\" theme=\"auto\" />\n</view>\n";
const TPL_PAGE_WXSS: &str = ".page-root {\n  width: 100%;\n  height: 100vh;\n}\n";
const TPL_PAGE_JS: &str =
    "const APP_OP = require(\"./app.op\");\n\nPage({\n  data: { opDoc: APP_OP },\n});\n";
const TPL_WASM_README: &str = "Build `jian_host_wechat.wasm.br` into this directory via:\n  bash scripts/build-wechat-wasm.sh <this-wasm-dir>\nor pass `--wasm <path/to/jian_host_wechat.wasm.br>` to `jian pack --target wechat`.\n";
