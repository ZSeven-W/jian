//! Declarative `Action` system, `Keystroke`, `KeyContext`, and `Keymap`.

use std::any::{Any, TypeId};
use std::fmt;

use bitflags::bitflags;

use crate::error::{UiError, UiResult};

bitflags! {
    /// Keyboard modifier bitmask shared across key events and keymap bindings.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Modifiers: u8 {
        const SHIFT   = 0b0001;
        const CONTROL = 0b0010;
        const ALT     = 0b0100;
        const META    = 0b1000;
    }
}

impl Modifiers {
    /// Convert into `jian_core::gesture::pointer::Modifiers` for `.op` runtime forwarding.
    pub fn to_core_modifiers(self) -> jian_core::gesture::pointer::Modifiers {
        let mut out = jian_core::gesture::pointer::Modifiers::empty();
        if self.contains(Self::SHIFT) {
            out |= jian_core::gesture::pointer::Modifiers::SHIFT;
        }
        if self.contains(Self::CONTROL) {
            out |= jian_core::gesture::pointer::Modifiers::CTRL;
        }
        if self.contains(Self::ALT) {
            out |= jian_core::gesture::pointer::Modifiers::ALT;
        }
        if self.contains(Self::META) {
            out |= jian_core::gesture::pointer::Modifiers::CMD;
        }
        out
    }
}

/// A normalized key combination such as `cmd-s` or `ctrl-shift-z`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Keystroke {
    /// Normalized lowercase key identifier (e.g. `"s"`, `"enter"`, `"tab"`, `"escape"`).
    pub key: String,
    pub modifiers: Modifiers,
}

impl Keystroke {
    /// Construct a normalized keystroke from a key name and modifiers.
    pub fn new(key: impl Into<String>, modifiers: Modifiers) -> Self {
        Self {
            key: normalize_key_name(key.into()),
            modifiers,
        }
    }

    /// Parse a dash-separated keystroke string such as `"cmd-s"`, `"ctrl-shift-p"`, `"escape"`.
    pub fn parse(input: &str) -> UiResult<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(UiError::InvalidKeystroke {
                input: input.to_string(),
                reason: "empty keystroke",
            });
        }
        let parts: Vec<&str> = trimmed.split('-').collect();
        let mut modifiers = Modifiers::empty();
        let mut key_part: Option<&str> = None;

        for (idx, part) in parts.iter().enumerate() {
            let lower = part.trim().to_ascii_lowercase();
            let is_last = idx + 1 == parts.len();
            match lower.as_str() {
                "shift" if !is_last => modifiers |= Modifiers::SHIFT,
                "ctrl" | "control" if !is_last => modifiers |= Modifiers::CONTROL,
                "alt" | "opt" | "option" if !is_last => modifiers |= Modifiers::ALT,
                "cmd" | "super" | "meta" if !is_last => modifiers |= Modifiers::META,
                "" => {
                    return Err(UiError::InvalidKeystroke {
                        input: input.to_string(),
                        reason: "empty segment in keystroke",
                    });
                }
                _ if is_last => {
                    key_part = Some(part.trim());
                }
                _ => {
                    return Err(UiError::InvalidKeystroke {
                        input: input.to_string(),
                        reason: "unknown modifier before key",
                    });
                }
            }
        }

        let Some(key) = key_part else {
            return Err(UiError::InvalidKeystroke {
                input: input.to_string(),
                reason: "missing key token",
            });
        };

        Ok(Self::new(key, modifiers))
    }
}

fn normalize_key_name(mut key: String) -> String {
    // Keep the caller's allocation for the common, already canonical names.
    key.make_ascii_lowercase();
    if key == " " {
        return "space".to_string();
    }
    match key.trim() {
        "esc" => "escape".to_string(),
        "return" => "enter".to_string(),
        "spacebar" => "space".to_string(),
        "del" => "delete".to_string(),
        name if name.len() == key.len() => key,
        name => name.to_string(),
    }
}

/// Trait implemented by declarative user/application actions (see [`crate::actions!`]).
pub trait Action: Any + fmt::Debug + Send + Sync + 'static {
    /// Stable qualified action name (e.g. `"editor::Save"`).
    fn name(&self) -> &'static str;

    /// Clone this action into a type-erased box.
    fn boxed_clone(&self) -> Box<dyn Action>;

    /// Upcast to `&dyn Any` for typed action handler dispatch.
    fn as_any(&self) -> &dyn Any;

    /// Concrete Rust `TypeId` of this action.
    fn action_type_id(&self) -> TypeId {
        TypeId::of::<Self>()
    }
}

/// Command selected in a system tray or taskbar menu. The native host
/// validates its identifier against the app's configured actions before
/// dispatching. Treat external launch requests as untrusted input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopCommand {
    pub id: String,
}

impl Action for DesktopCommand {
    fn name(&self) -> &'static str {
        "jian::DesktopCommand"
    }

    fn boxed_clone(&self) -> Box<dyn Action> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Declaratively define unit [`Action`] structs.
///
/// ```
/// jian_ui::actions!(editor, [Save, Undo, Redo]);
/// jian_ui::actions!([Quit]);
/// ```
#[macro_export]
macro_rules! actions {
    ($namespace:ident, [ $($name:ident),* $(,)? ]) => {
        $(
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
            pub struct $name;

            impl $crate::Action for $name {
                fn name(&self) -> &'static str {
                    concat!(stringify!($namespace), "::", stringify!($name))
                }

                fn boxed_clone(&self) -> Box<dyn $crate::Action> {
                    Box::new(*self)
                }

                fn as_any(&self) -> &dyn ::std::any::Any {
                    self
                }
            }
        )*
    };
    ([ $($name:ident),* $(,)? ]) => {
        $(
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
            pub struct $name;

            impl $crate::Action for $name {
                fn name(&self) -> &'static str {
                    stringify!($name)
                }

                fn boxed_clone(&self) -> Box<dyn $crate::Action> {
                    Box::new(*self)
                }

                fn as_any(&self) -> &dyn ::std::any::Any {
                    self
                }
            }
        )*
    };
}

/// A single scope tag pushed by an element onto the active key-context stack.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyContext {
    tags: Vec<String>,
}

impl KeyContext {
    /// Construct a `KeyContext` containing one or more whitespace-separated tags.
    pub fn new(spec: impl AsRef<str>) -> Self {
        let tags = spec
            .as_ref()
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        Self { tags }
    }

    /// Add an additional tag to this context node.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    pub fn contains(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }
}

/// Binds a [`Keystroke`] (optionally restricted to a context predicate) to an [`Action`].
pub struct KeyBinding {
    pub keystroke: Keystroke,
    /// Optional space-separated required context tags (e.g. `"Workspace Editor"`).
    /// `None` matches globally.
    pub context: Option<String>,
    action: Box<dyn Action>,
}

impl fmt::Debug for KeyBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyBinding")
            .field("keystroke", &self.keystroke)
            .field("context", &self.context)
            .field("action", &self.action.name())
            .finish()
    }
}

impl KeyBinding {
    /// Create a keybinding from a keystroke string (e.g. `"cmd-s"`), an action, and an
    /// optional space-separated context predicate (e.g. `Some("Editor")`).
    pub fn new<A: Action>(keystroke: &str, action: A, context: Option<&str>) -> UiResult<Self> {
        Ok(Self {
            keystroke: Keystroke::parse(keystroke)?,
            context: context
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty()),
            action: Box::new(action),
        })
    }

    /// Create a keybinding directly from a constructed [`Keystroke`].
    pub fn from_keystroke<A: Action>(
        keystroke: Keystroke,
        action: A,
        context: Option<&str>,
    ) -> Self {
        Self {
            keystroke,
            context: context
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty()),
            action: Box::new(action),
        }
    }

    pub fn action(&self) -> &dyn Action {
        self.action.as_ref()
    }

    /// Returns `Some((deepest_depth, predicate_tag_count))` if all predicate tags are
    /// satisfied by the active context stack (ordered root -> leaf).
    fn match_specificity(&self, active_stack: &[KeyContext]) -> Option<(usize, usize)> {
        let Some(predicate) = self.context.as_deref() else {
            return Some((0, 0));
        };
        let required: Vec<&str> = predicate.split_whitespace().collect();
        if required.is_empty() {
            return Some((0, 0));
        }
        let mut deepest = 0usize;
        for req in &required {
            let found_depth = active_stack
                .iter()
                .enumerate()
                .rev()
                .find(|(_, ctx)| ctx.contains(req))
                .map(|(idx, _)| idx + 1);
            let depth = found_depth?;
            deepest = deepest.max(depth);
        }
        Some((deepest, required.len()))
    }
}

/// Hierarchical keymap resolving `(Keystroke, &[KeyContext])` to the most specific [`Action`].
#[derive(Debug, Default)]
pub struct Keymap {
    bindings: Vec<KeyBinding>,
}

impl Keymap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one or more keybindings; later bindings break specificity ties.
    pub fn bind(&mut self, bindings: impl IntoIterator<Item = KeyBinding>) {
        self.bindings.extend(bindings);
    }

    pub fn clear(&mut self) {
        self.bindings.clear();
    }

    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Resolve the best matching action for `keystroke` given the active context stack
    /// (ordered from root to innermost focused element).
    pub fn resolve(
        &self,
        keystroke: &Keystroke,
        active_stack: &[KeyContext],
    ) -> Option<Box<dyn Action>> {
        let mut best: Option<((usize, usize, usize), &KeyBinding)> = None;
        for (order, binding) in self.bindings.iter().enumerate() {
            if binding.keystroke != *keystroke {
                continue;
            }
            if let Some((depth, count)) = binding.match_specificity(active_stack) {
                let score = (depth, count, order);
                if best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score > *best_score)
                {
                    best = Some((score, binding));
                }
            }
        }
        best.map(|(_, binding)| binding.action.boxed_clone())
    }
}
