#[cfg(not(target_arch = "wasm32"))]
mod server;

#[cfg(not(target_arch = "wasm32"))]
fn load(file: &str) -> Result<jian_ui::scene3d::Model3d, String> {
    let mut data = std::fs::read(file).map_err(|e| e.to_string())?;
    if file.ends_with(".json") {
        data = jian_model::Recipe::parse(&data)?.compile()?;
    }
    let root = std::path::Path::new(file)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let root = root.parent().ok_or("invalid model directory")?;
    jian_ui::scene3d::Model3d::from_bytes_with(&data, |uri| {
        let path = root.join(uri).canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(root) || !path.is_file() {
            return Err("asset outside model directory".into());
        }
        std::fs::read(path).map_err(|e| e.to_string())
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    use jian_model::{preview, Recipe};
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let number = |s: Option<&String>, default: f32| {
        s.map_or(Ok(default), |s| {
            s.parse().map_err(|_| "expected a number".to_owned())
        })
    };
    let usage="jian-model schema | build INPUT.json OUTPUT.glb | inspect INPUT | preview INPUT OUTPUT.png [yaw pitch [clip seconds]] | drop INPUT | mcp DIRECTORY";
    match args.as_slice() {
        [cmd] if cmd == "schema" => println!("{}", schemars::schema_for!(Recipe).to_value()),
        [cmd, path] if cmd == "mcp" => server::serve(path).await?,
        [cmd, input, output] if cmd == "build" => {
            let recipe = Recipe::parse(&std::fs::read(input).map_err(|e| e.to_string())?)?;
            let glb = recipe.compile()?;
            if std::path::Path::new(output)
                .extension()
                .is_none_or(|s| s != "glb")
            {
                return Err("expected .glb output".into());
            }
            std::fs::write(output, glb).map_err(|e| e.to_string())?;
        }
        [cmd, input] if cmd == "inspect" => println!("{}", preview::inspect(&load(input)?)?),
        [cmd, input] if cmd == "drop" => {
            println!("{}", preview::drop_test(&load(input)?, [0.; 3])?)
        }
        [cmd, input, output, rest @ ..] if cmd == "preview" && rest.len() <= 4 => {
            if !output.ends_with(".png") {
                return Err("expected .png output".into());
            }
            let bytes = preview::render(
                &load(input)?,
                number(rest.first(), 22.)?,
                number(rest.get(1), 10.)?,
                rest.get(2).map(String::as_str),
                number(rest.get(3), 0.)?,
            )?;
            std::fs::write(output, bytes).map_err(|e| e.to_string())?;
        }
        [cmd] if cmd == "--help" || cmd == "-h" => println!("{usage}"),
        _ => return Err(usage.into()),
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
