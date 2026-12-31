//! Line-delimited, local stdio MCP. The caller mounts the view. No listener,
//! file operations, shell execution or general-purpose ASP writes are exposed.
use super::{graphics, session::Session};
use crate::Scenario;
use base64::Engine;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn catalogue(agent_only: bool) -> Value {
    let mut list = vec![
        json!({"name":"ui_context","description":"Get developer-declared intents and public status. Pass a revision as since to request only changes.","inputSchema":{"type":"object","properties":{"since":{"type":"integer","minimum":1}},"additionalProperties":false}}),
        json!({"name":"ui_act","description":"Check or perform one named action in the current revision. Preview validates without dispatch. Refresh stale contexts before planning again.","inputSchema":{"type":"object","required":["revision","intent","op"],"properties":{"revision":{"type":"integer","minimum":1},"intent":{"type":"string","maxLength":128},"op":{"enum":["click","commit"]},"text":{"type":"string","maxLength":16384},"preview":{"type":"boolean"}},"additionalProperties":false}}),
    ];
    if agent_only {
        return json!({"tools":list});
    }
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    let dev = json!([
        {"name":"ui_audit","description":"Find small, unnamed, blocked or offscreen controls with suggested repairs.","inputSchema":empty},
        {"name":"ui_fix_op","description":"Return a verified copy of an absolute-layout document with small or offscreen tap targets repaired. No file writes.",
         "inputSchema":{"type":"object","required":["document","width","height"],"properties":{"document":{"type":"object"},"width":{"type":"integer","minimum":1,"maximum":4096},"height":{"type":"integer","minimum":1,"maximum":4096}},"additionalProperties":false}},
        {"name":"ui_inspect","description":"Inspect the live semantic tree, bounds, focus, blockers and hit paths.","inputSchema":empty},
        {"name":"ui_run","description":"Replay Jian UI steps in order. Stop on failure. Record only synthetic test data when requested.",
         "inputSchema":{"type":"object","required":["steps"],"properties":{"steps":{"type":"array","items":{"type":"object","required":["op"],"properties":{"op":{"type":"string"}}}},"record":{"type":"boolean"},"repair":{"type":"boolean"}},"additionalProperties":false}},
        {"name":"ui_recording","description":"Return recorded actions and automatically generated regression assertions.","inputSchema":empty},
        {"name":"ui_screenshot","description":"Capture the current application frame as PNG using a local GPU.","inputSchema":empty},
        {"name":"ui_asp_inspect","description":"Request an ASP Observe inspection of embedded .op documents, including visible text.","inputSchema":empty},
        {"name":"ui_repair","description":"Try a recorded fallback locator on a missing ID. Returns the repaired plan. Does not edit files or change assertions.",
        "inputSchema":{"type":"object","required":["steps"],"properties":{"steps":{"type":"array","items":{"type":"object"}}},"additionalProperties":false}}
    ]);
    if let Value::Array(tools) = dev {
        list.extend(tools);
    }
    json!({"tools":list})
}
fn call(s: &mut Session, name: &str, args: &Value, agent_only: bool) -> Result<Value, String> {
    if agent_only && !matches!(name, "ui_context" | "ui_act") {
        return Err("unknown agent tool".into());
    }
    let mut error = false;
    let value = match name {
        "ui_context" => {
            if !args.is_null()
                && !args
                    .as_object()
                    .is_some_and(|o| o.keys().all(|k| k == "since"))
            {
                return Err("invalid context arguments".into());
            }
            let since = args
                .get("since")
                .map(|v| v.as_u64().filter(|n| *n > 0).ok_or("invalid revision"))
                .transpose()?;
            s.agent_context(since)?
        }
        "ui_act" => s.agent_act(
            serde_json::from_value(args.clone()).map_err(|_| "invalid action arguments")?,
        )?,
        "ui_audit" => s.audit()?,
        "ui_fix_op" => super::repair::repair(
            &args["document"].to_string(),
            serde_json::from_value(args["width"].clone()).map_err(|e| e.to_string())?,
            serde_json::from_value(args["height"].clone()).map_err(|e| e.to_string())?,
        )?,
        "ui_inspect" => s.inspect()?,
        "ui_recording" => s.recording(),
        "ui_asp_inspect" => s.asp()?,
        "ui_screenshot" => {
            let data = base64::engine::general_purpose::STANDARD.encode(graphics::png(&mut s.cx)?);
            return Ok(json!({"content":[{"type":"image","data":data,"mimeType":"image/png"}]}));
        }
        "ui_run" | "ui_repair" => {
            let mut plan = Scenario::parse(&json!({"steps":args["steps"]}).to_string())?;
            let repair = name == "ui_repair" || args["repair"] == true;
            let mut report = s.run(&mut plan, repair, args["record"] == true)?;
            error = report["ok"] != true;
            if repair && !error {
                report["plan"] = serde_json::to_value(&plan).map_err(|e| e.to_string())?;
            }
            if error {
                report["last_frame"] = s.inspect()?;
            }
            report
        }
        _ => return Err("unknown Jian UI tool".into()),
    };
    Ok(
        json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value,"isError":error}),
    )
}

fn rpc_error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

/// One client owns one UI session. Messages are consumed on its UI thread.
pub fn serve(s: &mut Session, input: impl BufRead, output: impl Write) -> std::io::Result<()> {
    serve_inner(s, input, output, false)
}

/// Restrict both discovery and dispatch to the two intent-based tools.
pub fn serve_agent(
    s: &mut Session,
    input: impl BufRead,
    output: impl Write,
) -> std::io::Result<()> {
    serve_inner(s, input, output, true)
}

fn serve_inner(
    s: &mut Session,
    mut input: impl BufRead,
    mut output: impl Write,
    agent_only: bool,
) -> std::io::Result<()> {
    use std::io::Read;
    let mut initialized = false;
    loop {
        let mut bytes = Vec::new();
        let size = input
            .by_ref()
            .take(1_048_577)
            .read_until(b'\n', &mut bytes)?;
        if size == 0 {
            break;
        }
        if size > 1_048_576 {
            writeln!(
                output,
                "{}",
                rpc_error(&Value::Null, -32600, "message exceeds 1 MiB")
            )?;
            break;
        }
        let response = match serde_json::from_slice::<Value>(&bytes) {
            Err(_) => rpc_error(&Value::Null, -32700, "invalid JSON"),
            Ok(msg) => {
                let id = &msg["id"];
                let method = msg["method"].as_str().unwrap_or_default();
                if msg["jsonrpc"] != "2.0" || method.is_empty() {
                    rpc_error(id, -32600, "invalid request")
                } else if msg.get("id").is_none() {
                    continue;
                } else {
                    let result = match method {
                        "initialize" => {
                            initialized = true;
                            let requested = msg["params"]["protocolVersion"]
                                .as_str()
                                .unwrap_or_default();
                            let version = match requested {
                                "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => {
                                    requested
                                }
                                _ => "2025-06-18",
                            };
                            Ok(
                                json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"jian-ui-test","version":env!("CARGO_PKG_VERSION")}}),
                            )
                        }
                        "ping" => Ok(json!({})),
                        _ if !initialized => Err(rpc_error(id, -32002, "initialize first")),
                        "tools/list" => Ok(catalogue(agent_only)),
                        "tools/call" => Ok(call(
                            s,
                            msg["params"]["name"].as_str().unwrap_or_default(),
                            &msg["params"]["arguments"],
                            agent_only,
                        )
                        .unwrap_or_else(
                            |e| json!({"isError":true,"content":[{"type":"text","text":e}]}),
                        )),
                        _ => Err(rpc_error(id, -32601, "unknown method")),
                    };
                    match result {
                        Ok(v) => json!({"jsonrpc":"2.0","id":id,"result":v}),
                        Err(e) => e,
                    }
                }
            }
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}
