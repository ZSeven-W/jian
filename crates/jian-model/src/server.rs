//! Standalone modeling MCP process. The game never opens an agent port.
//! Tool paths are leaf names inside the directory selected at launch.
use base64::{engine::general_purpose::STANDARD, Engine};
use jian_model::{preview, Recipe};
use jian_ui::scene3d::Model3d;
use rmcp::{
    handler::server::{tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, Content, ServerCapabilities, ServerInfo},
    tool, tool_handler, tool_router, ServerHandler, ServiceExt,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type ResultTool = Result<CallToolResult, rmcp::ErrorData>;

fn reply(result: Result<Value, String>) -> ResultTool {
    Ok(match result {
        Ok(value) => CallToolResult::success(vec![Content::json(value)?]),
        Err(reason) => CallToolResult::error(vec![Content::text(reason)]),
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Name {
    /// Local basename without extension. Letters, digits, dash and underscore only.
    name: String,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// Existing part ID, or the ID for a new part.
    id: String,
    /// Merge only these fields, for example `{"size":[0.2,1,0.3]}`. Null resets a field.
    #[serde(default)]
    patch: serde_json::Map<String, Value>,
    #[serde(default)]
    remove: bool,
}
#[derive(Deserialize, JsonSchema)]
struct View {
    /// 0 front, 90 side, 180 back.
    yaw: Option<f32>,
    pitch: Option<f32>,
    clip: Option<String>,
    seconds: Option<f32>,
}
#[derive(Deserialize, JsonSchema)]
struct DropArgs {
    impulse: Option<[f32; 3]>,
}

#[derive(Default)]
struct Session {
    history: Vec<Value>,
    current: Option<Value>,
}
impl Session {
    fn read(&self) -> Result<Value, String> {
        self.current
            .clone()
            .ok_or("create or open a model first".into())
    }
    fn apply(&mut self, doc: Value) -> Result<Value, String> {
        let bytes = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
        let glb = Recipe::parse(&bytes)?.compile()?;
        let result = preview::inspect(&Model3d::from_bytes(&glb)?)?;
        if let Some(old) = self.current.replace(doc) {
            if self.history.len() == 12 {
                self.history.remove(0);
            }
            self.history.push(old);
        }
        Ok(result)
    }
    fn edit(&mut self, e: Edit) -> Result<Value, String> {
        let mut doc = self.read()?;
        let parts = doc["parts"].as_array_mut().ok_or("invalid model")?;
        let index = parts.iter().position(|p| p["id"] == e.id);
        if e.remove {
            parts.remove(index.ok_or("unknown part")?);
        } else {
            if e.patch.contains_key("id") {
                return Err("use the id parameter only".into());
            }
            let i = index.unwrap_or_else(|| {
                parts.push(json!({"id":e.id}));
                parts.len() - 1
            });
            let p = parts[i].as_object_mut().ok_or("invalid part")?;
            for (k, v) in e.patch {
                if v.is_null() {
                    p.remove(&k);
                } else {
                    p.insert(k, v);
                }
            }
        }
        self.apply(doc)
    }
    fn glb(&self) -> Result<Vec<u8>, String> {
        Recipe::parse(&serde_json::to_vec(&self.read()?).map_err(|e| e.to_string())?)?.compile()
    }
}

#[derive(Clone)]
struct Tools {
    root: PathBuf,
    session: Arc<Mutex<Session>>,
    tool_router: ToolRouter<Self>,
}
impl Tools {
    fn file(&self, name: &Name, ext: &str) -> Result<PathBuf, String> {
        if name.name.is_empty()
            || name.name.len() > 128
            || !name
                .name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err("invalid basename".into());
        }
        Ok(self.root.join(format!("{}.{ext}", name.name)))
    }
    fn model(&self) -> Result<Model3d, String> {
        Model3d::from_bytes(&self.session.lock().unwrap().glb()?)
    }
}

#[tool_router]
impl Tools {
    #[tool(
        description = "Create a rigged model from named parts and optional animation tracks. Y up, +Z faces viewer, dimensions in meters. Shapes: box, sphere, cylinder, cone, torus, lathe, mesh, group. Returns bounds, joints and clips."
    )]
    async fn model_create(&self, Parameters(recipe): Parameters<Recipe>) -> ResultTool {
        reply(self.session.lock().unwrap().apply(json!(recipe)))
    }
    #[tool(description = "Read the current editable recipe with named parts and animation keys.")]
    async fn model_inspect(&self) -> ResultTool {
        reply(self.session.lock().unwrap().read())
    }
    #[tool(
        description = "Patch one named part, add it if absent, or remove it. Errors leave the previous model intact."
    )]
    async fn model_edit(&self, Parameters(e): Parameters<Edit>) -> ResultTool {
        reply(self.session.lock().unwrap().edit(e))
    }
    #[tool(
        description = "Add a new named animation or replace an existing clip. Each key is [seconds,x,y,z] in local space. Rotation values are degrees."
    )]
    async fn model_animate(
        &self,
        Parameters(clip): Parameters<jian_model::Animation>,
    ) -> ResultTool {
        let mut s = self.session.lock().unwrap();
        reply((|| {
            let mut doc = s.read()?;
            let clips = doc
                .as_object_mut()
                .ok_or("invalid model")?
                .entry("clips")
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or("invalid clips")?;
            clips.retain(|c| c["name"] != clip.name);
            clips.push(json!(clip));
            s.apply(doc)
        })())
    }
    #[tool(description = "Undo the last successful edit, create or open (12 states retained).")]
    async fn model_undo(&self) -> ResultTool {
        let mut s = self.session.lock().unwrap();
        reply(if let Some(old) = s.history.pop() {
            s.current = Some(old);
            s.read()
        } else {
            Err("no earlier version".into())
        })
    }
    #[tool(
        description = "See a GPU-rendered PNG of the current model. Yaw and pitch in degrees. Optionally sample a named clip at a time in seconds."
    )]
    async fn model_preview(&self, Parameters(v): Parameters<View>) -> ResultTool {
        match self.model().and_then(|m| {
            preview::render(
                &m,
                v.yaw.unwrap_or(22.),
                v.pitch.unwrap_or(10.),
                v.clip.as_deref(),
                v.seconds.unwrap_or(0.),
            )
        }) {
            Ok(png) => Ok(CallToolResult::success(vec![Content::image(
                STANDARD.encode(png),
                "image/png",
            )])),
            Err(e) => reply(Err(e)),
        }
    }
    #[tool(
        description = "Run a two-second rigid body drop test from 2 m with an optional XYZ impulse in N·s. Returns contacts and sampled positions for the fitted box."
    )]
    async fn model_simulate(&self, Parameters(p): Parameters<DropArgs>) -> ResultTool {
        reply(
            self.model()
                .and_then(|m| preview::drop_test(&m, p.impulse.unwrap_or([0.; 3]))),
        )
    }
    #[tool(
        description = "Open an editable recipe from the selected workspace by basename, without extension."
    )]
    async fn model_open(&self, Parameters(n): Parameters<Name>) -> ResultTool {
        reply((|| {
            let path = self
                .file(&n, "json")?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            if path.parent() != Some(self.root.as_path())
                || !path.is_file()
                || path.metadata().map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024
            {
                return Err("expected a local recipe below 8 MiB".into());
            }
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            self.session
                .lock()
                .unwrap()
                .apply(serde_json::from_slice(&data).map_err(|e| e.to_string())?)
        })())
    }
    #[tool(
        description = "Export GLB and editable JSON in the selected workspace. Choose a new basename to keep previous exports."
    )]
    async fn model_export(&self, Parameters(n): Parameters<Name>) -> ResultTool {
        reply((|| {
            let path = self.file(&n, "glb")?;
            let recipe = self.file(&n, "json")?;
            let s = self.session.lock().unwrap();
            let glb = s.glb()?;
            let data = serde_json::to_vec_pretty(&s.read()?).map_err(|e| e.to_string())?;
            let write = |path: &Path, bytes: &[u8]| {
                let mut f = std::fs::File::create_new(path).map_err(|e| e.to_string())?;
                f.write_all(bytes).map_err(|e| {
                    let _ = std::fs::remove_file(path);
                    e.to_string()
                })
            };
            write(&recipe, &data)?;
            if let Err(e) = write(&path, &glb) {
                let _ = std::fs::remove_file(&recipe);
                return Err(e);
            }
            Ok(json!({"glb":path,"json":recipe}))
        })())
    }
}
#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerInfo {
        ServerInfo{
            server_info:rmcp::model::Implementation::from_build_env(),
            capabilities:ServerCapabilities::builder().enable_tools().build(),
            instructions:Some("Use model_create or model_open, preview at yaw 0 and 90, adjust parts with model_edit, then model_export. Coordinates are local to the parent pivot. Use offset to move geometry away from the joint.".into()),
            ..Default::default()
        }
    }
}
pub async fn serve(dir: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let server = Tools {
        root: Path::new(dir).canonicalize().map_err(|e| e.to_string())?,
        session: Default::default(),
        tool_router: Tools::tool_router(),
    };
    server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| e.to_string())?
        .waiting()
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_edit_preserves_undo_history() {
        let mut session = Session::default();
        session
            .apply(json!({"name":"toy","parts":[{"id":"box"}]}))
            .unwrap();
        let before = session.read().unwrap();
        let edit =
            |patch: Value| serde_json::from_value(json!({"id":"box","patch":patch})).unwrap();
        assert!(session.edit(edit(json!({"parent":"box"}))).is_err());
        assert_eq!(session.read().unwrap(), before);
        assert!(session.history.is_empty());
        session.edit(edit(json!({"color":"#ff4444"}))).unwrap();
        assert_eq!(session.history, vec![before]);
    }
}
