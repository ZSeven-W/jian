use clap::{Args, Parser, Subcommand};
use jian_ui_test::{
    fixtures::Fixtures,
    tools::{design, graphics, market, profile, protocol, repair, session::Session},
    Scenario,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    version,
    about = "Run, inspect and profile native Jian UI applications and .op documents"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Args)]
struct Host {
    /// gallery, forms, editor, workspace, or island.
    #[arg(long, default_value = "gallery")]
    app: String,
    /// Mount a local .op document instead of a built-in application.
    #[arg(long)]
    op: Option<PathBuf>,
    /// In-memory storage and HTTP fixtures for documents.
    #[arg(long)]
    fixtures: Option<PathBuf>,
    /// Repeat for each deterministic font file.
    #[arg(long)]
    font: Vec<PathBuf>,
    /// Use a token file with the editor.
    #[arg(long)]
    tokens: Option<PathBuf>,
}
#[derive(Subcommand)]
enum Command {
    /// Execute a plan or a bundled scenario. Stops at the first failing step.
    Run {
        #[command(flatten)]
        host: Host,
        /// JSON file, or @editor, @forms, @narrow, @embedded.
        plan: String,
        #[arg(long)]
        inspect: bool,
        /// Write report.json and a PNG on failure.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Explicitly request a screenshot even on success.
        #[arg(long)]
        png: Option<PathBuf>,
        /// Record interactions and generate changed-state assertions. May include input text.
        #[arg(long)]
        record: Option<PathBuf>,
        /// Repair stale IDs using recorded semantic fallbacks. Verify on a fresh session.
        #[arg(long)]
        repair: Option<PathBuf>,
    },
    /// Inspect controls, scopes and hit paths.
    Inspect {
        #[command(flatten)]
        host: Host,
        #[arg(long)]
        asp: bool,
    },
    /// Diagnose occlusion, labels and touch target sizes.
    Audit {
        #[command(flatten)]
        host: Host,
    },
    /// Show the agent-facing context without field values or coordinates.
    Context {
        #[command(flatten)]
        host: Host,
    },
    /// Serve a stateful development session via local MCP stdio.
    Mcp {
        /// Expose only ui_context and ui_act. Hide raw automation and screenshots.
        #[arg(long)]
        agent_only: bool,
        #[command(flatten)]
        host: Host,
    },
    /// Generate or compare multilingual Gallery baselines.
    Matrix {
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        baseline: Option<PathBuf>,
        #[arg(long)]
        font: Vec<PathBuf>,
        #[arg(long)]
        png: bool,
        #[arg(long, default_value_t = 0)]
        threshold: u8,
    },
    /// Compare full and incremental rendering for forms, a large list and a 3D viewport.
    Profile {
        /// Include a separate CPU-only pass with fallback reasons and planned pixmap upload sizes.
        #[arg(long)]
        explain: bool,
        #[arg(long, default_value_t = 20)]
        runs: usize,
        #[arg(long)]
        gpu: bool,
        #[arg(long)]
        font: Vec<PathBuf>,
    },
    /// Exercise scrolling, composition, shared text and optional GPU scenes without a desktop.
    Stress {
        #[arg(long, default_value_t = 20)]
        runs: usize,
        #[arg(long)]
        gpu: bool,
    },
    /// Validate and repair a copy of an absolute-layout document.
    FixOp {
        source: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 390)]
        width: u32,
        #[arg(long, default_value_t = 844)]
        height: u32,
    },
    /// Search the component catalog or export an offline browser.
    Market {
        #[arg(default_value = "")]
        query: String,
        #[arg(long)]
        catalog: Option<PathBuf>,
        #[arg(long)]
        html: Option<PathBuf>,
        #[arg(long)]
        export: Option<PathBuf>,
    },
    /// Install a component into a new desktop app with an interaction test.
    New {
        component: String,
        dir: PathBuf,
        #[arg(long)]
        catalog: Option<PathBuf>,
        #[arg(long)]
        tokens: Option<PathBuf>,
        /// Resolve Jian dependencies from this checkout instead of crates.io.
        #[arg(long)]
        local: Option<PathBuf>,
    },
    /// Export a versioned design-token document.
    Tokens {
        #[arg(long, default_value = "dark")]
        theme: String,
        #[arg(long, default_value = "default")]
        density: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn read(p: &Path) -> Result<String, String> {
    fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}
fn read_opt(p: Option<&Path>) -> Result<Option<String>, String> {
    p.map(read).transpose()
}
fn new_file(p: &Path, data: &[u8]) -> Result<(), String> {
    let mut f = fs::File::create_new(p).map_err(|e| format!("{}: {e}", p.display()))?;
    f.write_all(data).map_err(|e| e.to_string())
}
fn json_file(p: &Path, value: &Value) -> Result<(), String> {
    new_file(
        p,
        &serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
}
fn fonts(paths: &[PathBuf]) -> Result<Vec<Vec<u8>>, String> {
    paths
        .iter()
        .map(|p| {
            let b = fs::read(p).map_err(|e| e.to_string())?;
            if !b.starts_with(b"OTTO") && !b.starts_with(b"ttcf") && !b.starts_with(&[0, 1, 0, 0]) {
                return Err("expected a TTF, OTF or TTC font".into());
            }
            Ok(b)
        })
        .collect()
}
fn tokens(path: Option<&Path>) -> Result<Value, String> {
    if let Some(p) = path {
        serde_json::from_str(&read(p)?).map_err(|e| e.to_string())
    } else {
        design::tokens("dark", "default")
    }
}
impl Host {
    fn start(&self) -> Result<Session, String> {
        if self.tokens.is_some() && (self.app != "editor" || self.op.is_some()) {
            return Err("--tokens needs --app editor".into());
        }
        let fixtures = match &self.fixtures {
            None => Fixtures::default(),
            Some(p) => serde_json::from_str(&read(p)?).map_err(|e| e.to_string())?,
        };
        Session::new(
            &self.app,
            read_opt(self.op.as_deref())?.as_deref(),
            &fixtures,
            design::apply(&tokens(self.tokens.as_deref())?)?,
            &fonts(&self.font)?,
            "",
        )
    }
}
fn plan_text(s: &str) -> Result<String, String> {
    Ok(match s {
        "@forms" => include_str!("../scenarios/forms.json").into(),
        "@narrow" => include_str!("../scenarios/narrow.json").into(),
        "@editor" => include_str!("../scenarios/editor.json").into(),
        "@embedded" => include_str!("../scenarios/embedded.json").into(),
        _ => read(Path::new(s))?,
    })
}
fn execute(command: Command) -> Result<Option<Value>, String> {
    let result = match command {
        Command::Audit { host } => host.start()?.audit()?,
        Command::Context { host } => host.start()?.agent_context(None)?,
        Command::Mcp { host, agent_only } => {
            let mut s = host.start()?;
            let input = std::io::stdin();
            let output = std::io::stdout();
            if agent_only {
                protocol::serve_agent(&mut s, input.lock(), output.lock())
            } else {
                protocol::serve(&mut s, input.lock(), output.lock())
            }
            .map_err(|e| e.to_string())?;
            return Ok(None);
        }
        Command::Inspect { host, asp } => {
            let mut s = host.start()?;
            if asp {
                s.asp()?
            } else {
                s.inspect()?
            }
        }
        Command::Run {
            mut host,
            plan,
            inspect,
            out,
            png,
            record,
            repair,
        } => {
            if plan == "@editor" && host.app == "gallery" {
                host.app = "editor".into();
            }
            let mut plan = Scenario::parse(&plan_text(&plan)?)?;
            let mut session = host.start()?;
            let mut result = session.run(&mut plan, repair.is_some(), record.is_some())?;
            let failed = result["ok"] != true;
            if inspect || failed {
                result["last_frame"] = session.inspect()?;
            }
            if let Some(dir) = &out {
                fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let destination = png.or_else(|| {
                out.as_ref()
                    .filter(|_| failed)
                    .map(|d| d.join("failure.png"))
            });
            if let Some(path) = destination {
                let capture =
                    graphics::png(&mut session.cx).and_then(|data| new_file(&path, &data));
                match capture {
                    Ok(()) => result["png"] = json!(path),
                    Err(e) => {
                        result["ok"] = json!(false);
                        result["capture_error"] = json!(e);
                    }
                }
            }
            if !failed {
                let mut pending = vec![];
                if let Some(p) = record {
                    pending.push((p, session.recording()));
                }
                if let Some(p) = repair {
                    pending.push((p, serde_json::to_value(&plan).unwrap()));
                }
                for (p, doc) in pending {
                    let replay = Scenario::parse(&doc.to_string())?.run(&mut host.start()?.cx);
                    if !replay.ok {
                        return Err(format!(
                            "generated plan failed fresh replay: {:?}",
                            replay.failure
                        ));
                    }
                    json_file(&p, &doc)?;
                }
            }
            if let Some(dir) = out {
                graphics::save_json(&dir.join("report.json"), &result)?;
            }
            result
        }
        Command::Matrix {
            out,
            baseline,
            font,
            png,
            threshold,
        } => graphics::Matrix {
            out: &out,
            baseline: baseline.as_deref(),
            fonts: &fonts(&font)?,
            threshold,
            gpu: png,
        }
        .run()?,
        Command::Stress { runs, gpu } => jian_ui_test::tools::stress::run(runs, gpu)?,
        Command::Profile {
            runs,
            gpu,
            font,
            explain,
        } => {
            let fonts = fonts(&font)?;
            let mut workloads = vec![];
            for app in ["workspace", "forms", "island"] {
                workloads.push(profile::profile(app, runs, gpu, &fonts)?);
            }
            let mut report = json!({"ok":true,"workloads":workloads});
            if explain {
                report["diagnostics"] = profile::explain(&fonts)?;
            }
            report
        }
        Command::Tokens {
            theme,
            density,
            out,
        } => {
            let value = design::tokens(&theme, &density)?;
            if let Some(p) = out {
                json_file(&p, &value)?;
            }
            value
        }
        Command::FixOp {
            source,
            out,
            width,
            height,
        } => {
            if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
                return Err("invalid viewport".into());
            }
            let result = repair::repair(&read(&source)?, width, height)?;
            json_file(&out, &result["document"])?;
            json!({"ok":true,"edits":result["edits"],"out":out})
        }
        Command::Market {
            query,
            catalog,
            html,
            export,
        } => {
            let list = market::catalog(read_opt(catalog.as_deref())?.as_deref())?;
            let results = market::search(&list, &query);
            let values = json!(results);
            if let Some(path) = export {
                json_file(&path, &values)?;
            }
            if let Some(path) = html {
                new_file(&path, market::browse(&results).as_bytes())?;
            }
            json!({"ok":true,"items":values})
        }
        Command::New {
            component,
            dir,
            catalog,
            local,
            tokens: token_path,
        } => {
            let list = market::catalog(read_opt(catalog.as_deref())?.as_deref())?;
            market::install(
                &list,
                &component,
                &dir,
                local.as_deref(),
                &tokens(token_path.as_deref())?,
            )?
        }
    };
    Ok(Some(result))
}
pub fn entry() -> ExitCode {
    match execute(Cli::parse().command) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(v)) => {
            println!("{v}");
            ExitCode::from(if v["ok"] != false {
                0
            } else if v.get("capture_error").is_some() && v.get("failure").is_none() {
                2
            } else {
                1
            })
        }
        Err(e) => {
            println!("{}", json!({"ok":false,"error":e}));
            ExitCode::from(2)
        }
    }
}
