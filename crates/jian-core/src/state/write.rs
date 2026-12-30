//! Shared state write implementation used by all action write entry points.

use super::path::PathError;
use super::{Scope, Segment, StateGraph, StatePath};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WriteError {
    #[error("{0}")]
    Path(#[from] PathError),
    #[error("write target requires an active {0} context")]
    MissingContext(&'static str),
    #[error("write target root does not exist")]
    MissingRoot,
    #[error("write target intermediate container does not exist")]
    MissingIntermediate,
    #[error("write target container type mismatch")]
    TypeMismatch,
    #[error("array index {index} out of bounds for length {len}")]
    OutOfBounds { index: usize, len: usize },
}

impl StateGraph {
    /// Write a value at `path` using the shared nested-write semantics.
    /// Top-level writes keep their historical create-or-update behavior.
    /// Nested writes clone the existing root value, validate every segment,
    /// and commit the updated root once through the scope setter. Any failure
    /// leaves the root and mutation version untouched.
    pub fn write_path(
        &self,
        path: &StatePath,
        value: Value,
        context_page: Option<&str>,
        context_node: Option<&str>,
    ) -> Result<(), WriteError> {
        path.check_writable()?;
        let Segment::Key(root_key) = &path.segments[0] else {
            return Err(WriteError::Path(PathError::IndexedWriteRoot));
        };
        if path.segments.len() == 1 {
            return self.set_scope_root(path.scope, root_key, value, context_page, context_node);
        }
        let mut root_value = self
            .scope_root_value(path.scope, root_key, context_page, context_node)?
            .ok_or(WriteError::MissingRoot)?;
        write_nested(&mut root_value, &path.segments[1..], value)?;
        self.set_scope_root(path.scope, root_key, root_value, context_page, context_node)
    }

    /// Validate that `path` is writable in the current context without
    /// mutating state. Used by paste before reading the system clipboard.
    pub fn validate_write_path(
        &self,
        path: &StatePath,
        context_page: Option<&str>,
        context_node: Option<&str>,
    ) -> Result<(), WriteError> {
        path.check_writable()?;
        let Segment::Key(root_key) = &path.segments[0] else {
            return Err(WriteError::Path(PathError::IndexedWriteRoot));
        };
        if path.segments.len() == 1 {
            return match path.scope {
                Scope::Page if context_page.is_none() => Err(WriteError::MissingContext("$page")),
                Scope::SelfNode if context_node.is_none() => {
                    Err(WriteError::MissingContext("$self"))
                }
                Scope::Route | Scope::Storage | Scope::Viewport => {
                    Err(WriteError::Path(PathError::ReadOnlyScope(path.scope)))
                }
                _ => {
                    let _ = root_key;
                    Ok(())
                }
            };
        }
        let root_value = self
            .scope_root_value(path.scope, root_key, context_page, context_node)?
            .ok_or(WriteError::MissingRoot)?;
        validate_nested(&root_value, &path.segments[1..])
    }

    fn scope_root_value(
        &self,
        scope: Scope,
        root_key: &str,
        context_page: Option<&str>,
        context_node: Option<&str>,
    ) -> Result<Option<Value>, WriteError> {
        let value = match scope {
            Scope::App => self.app.borrow().get(root_key).map(|signal| signal.get().0),
            Scope::Vars => self
                .vars
                .borrow()
                .get(root_key)
                .map(|signal| signal.get().0),
            Scope::Page => {
                let page = context_page.ok_or(WriteError::MissingContext("$page"))?;
                self.page
                    .borrow()
                    .get(page)
                    .and_then(|fields| fields.get(root_key))
                    .map(|signal| signal.get().0)
            }
            Scope::SelfNode => {
                let node = context_node.ok_or(WriteError::MissingContext("$self"))?;
                self.self_
                    .borrow()
                    .get(&(context_page.unwrap_or("").to_owned(), node.to_owned()))
                    .and_then(|fields| fields.get(root_key))
                    .map(|signal| signal.get().0)
            }
            Scope::Route | Scope::Storage | Scope::Viewport => {
                return Err(WriteError::Path(PathError::ReadOnlyScope(scope)));
            }
        };
        Ok(value)
    }

    fn set_scope_root(
        &self,
        scope: Scope,
        root_key: &str,
        value: Value,
        context_page: Option<&str>,
        context_node: Option<&str>,
    ) -> Result<(), WriteError> {
        match scope {
            Scope::App => self.app_set(root_key, value),
            Scope::Vars => self.vars_set(root_key, value),
            Scope::Page => {
                let page = context_page.ok_or(WriteError::MissingContext("$page"))?;
                self.page_set(page, root_key, value);
            }
            Scope::SelfNode => {
                let node = context_node.ok_or(WriteError::MissingContext("$self"))?;
                self.self_set(context_page.unwrap_or(""), node, root_key, value);
            }
            Scope::Route | Scope::Storage | Scope::Viewport => {
                return Err(WriteError::Path(PathError::ReadOnlyScope(scope)));
            }
        }
        Ok(())
    }
}

fn write_nested(current: &mut Value, segments: &[Segment], value: Value) -> Result<(), WriteError> {
    let Some((first, rest)) = segments.split_first() else {
        *current = value;
        return Ok(());
    };
    match first {
        Segment::Key(key) => {
            let Value::Object(map) = current else {
                return Err(WriteError::TypeMismatch);
            };
            if rest.is_empty() {
                map.insert(key.clone(), value);
                return Ok(());
            }
            let next = map.get_mut(key).ok_or(WriteError::MissingIntermediate)?;
            write_nested(next, rest, value)
        }
        Segment::Index(index) => {
            let Value::Array(items) = current else {
                return Err(WriteError::TypeMismatch);
            };
            let len = items.len();
            let Some(next) = items.get_mut(*index) else {
                return Err(WriteError::OutOfBounds { index: *index, len });
            };
            if rest.is_empty() {
                *next = value;
                return Ok(());
            }
            write_nested(next, rest, value)
        }
    }
}

fn validate_nested(current: &Value, segments: &[Segment]) -> Result<(), WriteError> {
    let Some((first, rest)) = segments.split_first() else {
        return Ok(());
    };
    match first {
        Segment::Key(key) => {
            let Value::Object(map) = current else {
                return Err(WriteError::TypeMismatch);
            };
            if rest.is_empty() {
                return Ok(());
            }
            let next = map.get(key).ok_or(WriteError::MissingIntermediate)?;
            validate_nested(next, rest)
        }
        Segment::Index(index) => {
            let Value::Array(items) = current else {
                return Err(WriteError::TypeMismatch);
            };
            let Some(next) = items.get(*index) else {
                return Err(WriteError::OutOfBounds {
                    index: *index,
                    len: items.len(),
                });
            };
            if rest.is_empty() {
                return Ok(());
            }
            validate_nested(next, rest)
        }
    }
}
