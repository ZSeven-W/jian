//! Explicit in-memory substitutes. An unknown route always fails locally.
use async_trait::async_trait;
use jian_core::{
    action::services::{HttpRequest, HttpResponse, NetworkClient, ServiceError, StorageBackend},
    Runtime,
};
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[derive(Default, Clone)]
pub struct MemoryStore(pub Rc<RefCell<BTreeMap<String, Value>>>);
#[async_trait(?Send)]
impl StorageBackend for MemoryStore {
    async fn get(&self, k: &str) -> Result<Option<Value>, ServiceError> {
        Ok(self.0.borrow().get(k).cloned())
    }
    async fn set(&self, k: &str, v: Value) -> Result<(), ServiceError> {
        self.0.borrow_mut().insert(k.to_owned(), v);
        Ok(())
    }
    async fn delete(&self, k: &str) -> Result<(), ServiceError> {
        self.0.borrow_mut().remove(k);
        Ok(())
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        self.0.borrow_mut().clear();
        Ok(())
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        Ok(self.0.borrow().keys().cloned().collect())
    }
}

#[derive(Default, Clone)]
pub struct FakeHttp {
    routes: BTreeMap<(String, String), HttpResponse>,
    pub calls: Rc<RefCell<Vec<(String, String)>>>,
}

impl FakeHttp {
    pub fn respond(&mut self, method: &str, url: &str, status: u16, body: Value) {
        self.routes.insert(
            (method.to_ascii_uppercase(), url.to_owned()),
            HttpResponse {
                status,
                headers: BTreeMap::new(),
                body,
            },
        );
    }
}

#[async_trait(?Send)]
impl NetworkClient for FakeHttp {
    async fn request(&self, req: HttpRequest) -> Result<HttpResponse, String> {
        let key = (req.method.to_ascii_uppercase(), req.url);
        self.calls.borrow_mut().push(key.clone());
        self.routes
            .get(&key)
            .cloned()
            .ok_or_else(|| "unregistered test route".into())
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixtures {
    #[serde(default)]
    pub storage: BTreeMap<String, Value>,
    #[serde(default)]
    pub http: Vec<Route>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub body: Value,
}

impl Fixtures {
    pub fn install(&self, rt: &mut Runtime) -> (MemoryStore, FakeHttp) {
        let store = MemoryStore(Rc::new(RefCell::new(self.storage.clone())));
        let mut http = FakeHttp::default();
        for r in &self.http {
            http.respond(&r.method, &r.url, r.status, r.body.clone());
        }
        rt.storage = Rc::new(store.clone());
        rt.network = Rc::new(http.clone());
        rt.set_full_storage_mirror(true);
        rt.state.replace_storage(&self.storage);
        (store, http)
    }
}
