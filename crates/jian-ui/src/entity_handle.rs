//! Typed and type-erased entity handles (`EntityId`, `Entity<T>`, `WeakEntity<T>`,
//! `AnyEntity`, `AnyView`) and `Subscription`.

use std::any::{type_name, TypeId};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::element::{AnyElement, IntoElement, Render};
use crate::entity::{App, Context};
use crate::error::{UiError, UiResult};
use crate::window::Window;

static NEXT_ENTITY_ID: AtomicU64 = AtomicU64::new(1);

/// Opaque unique identifier for an entity owned by [`App`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityId(u64);

impl EntityId {
    pub(crate) fn next() -> Self {
        Self(NEXT_ENTITY_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EntityId({})", self.0)
    }
}

/// Internal ref-counted lifetime token; dropping the last strong [`Entity<T>`]
/// enqueues its [`EntityId`] for reaping in [`App`].
pub(crate) struct EntityToken {
    pub(crate) id: EntityId,
    pub(crate) dropped_queue: Rc<RefCell<Vec<EntityId>>>,
}

impl Drop for EntityToken {
    fn drop(&mut self) {
        self.dropped_queue.borrow_mut().push(self.id);
    }
}

/// Strong typed handle to an entity stored in [`App`].
pub struct Entity<T: 'static> {
    pub(crate) token: Rc<EntityToken>,
    pub(crate) _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for Entity<T> {
    fn clone(&self) -> Self {
        Self {
            token: Rc::clone(&self.token),
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> fmt::Debug for Entity<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entity")
            .field("id", &self.token.id)
            .field("type", &type_name::<T>())
            .finish()
    }
}

impl<T: 'static> PartialEq for Entity<T> {
    fn eq(&self, other: &Self) -> bool {
        self.token.id == other.token.id
    }
}

impl<T: 'static> Eq for Entity<T> {}

impl<T: 'static> Entity<T> {
    pub fn entity_id(&self) -> EntityId {
        self.token.id
    }

    /// Downgrade to a non-owning [`WeakEntity<T>`].
    pub fn downgrade(&self) -> WeakEntity<T> {
        WeakEntity {
            id: self.token.id,
            token: Rc::downgrade(&self.token),
            _marker: PhantomData,
        }
    }

    /// Erase the concrete type while preserving ownership.
    pub fn into_any(self) -> AnyEntity {
        AnyEntity {
            token: self.token,
            type_id: TypeId::of::<T>(),
            type_name: type_name::<T>(),
        }
    }

    /// Borrow `T` immutably from [`App`]. Panics if this entity is currently leased
    /// mutably on the call stack.
    pub fn read<'a>(&self, app: &'a App) -> &'a T {
        self.try_read(app).unwrap_or_else(|err| panic!("{err}"))
    }

    /// Fallible immutable read of `T` from [`App`].
    pub fn try_read<'a>(&self, app: &'a App) -> UiResult<&'a T> {
        app.try_read_entity::<T>(self.token.id)
    }

    /// Mutably lease `T` with a [`Context<T>`].
    ///
    /// # Panics
    /// Explicitly panics on reentrant mutable update of the same `Entity<T>`
    /// (GPUI single-borrow lease invariant). Schedule follow-up mutations via
    /// [`Context::defer`] instead.
    pub fn update<R>(&self, app: &mut App, f: impl FnOnce(&mut T, &mut Context<T>) -> R) -> R {
        self.try_update(app, f)
            .unwrap_or_else(|err| panic!("{err}"))
    }

    /// Fallible mutable lease of `T` returning [`UiError::ReentrantEntityBorrow`]
    /// if the entity is already leased on the stack.
    pub fn try_update<R>(
        &self,
        app: &mut App,
        f: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> UiResult<R> {
        app.try_update_entity(self.clone(), f)
    }
}

/// Weak non-owning handle to an [`Entity<T>`].
pub struct WeakEntity<T: 'static> {
    id: EntityId,
    token: Weak<EntityToken>,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for WeakEntity<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            token: self.token.clone(),
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> fmt::Debug for WeakEntity<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WeakEntity")
            .field("id", &self.id)
            .field("type", &type_name::<T>())
            .finish()
    }
}

impl<T: 'static> WeakEntity<T> {
    pub fn entity_id(&self) -> EntityId {
        self.id
    }

    /// Upgrade to a strong [`Entity<T>`] if at least one strong handle still exists.
    pub fn upgrade(&self) -> Option<Entity<T>> {
        self.token.upgrade().map(|token| Entity {
            token,
            _marker: PhantomData,
        })
    }

    /// Update the entity if it is still alive; returns `Err(UiError::EntityNotFound)`
    /// once dropped.
    pub fn update<R>(
        &self,
        app: &mut App,
        f: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> UiResult<R> {
        let Some(entity) = self.upgrade() else {
            return Err(UiError::EntityNotFound {
                id: self.id.raw(),
                type_name: type_name::<T>(),
            });
        };
        entity.try_update(app, f)
    }
}

/// Type-erased strong handle to any entity in [`App`].
#[derive(Clone)]
pub struct AnyEntity {
    token: Rc<EntityToken>,
    type_id: TypeId,
    type_name: &'static str,
}

impl AnyEntity {
    pub fn entity_id(&self) -> EntityId {
        self.token.id
    }

    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    pub fn downcast<T: 'static>(&self) -> UiResult<Entity<T>> {
        if self.type_id == TypeId::of::<T>() {
            Ok(Entity {
                token: Rc::clone(&self.token),
                _marker: PhantomData,
            })
        } else {
            Err(UiError::EntityTypeMismatch {
                id: self.token.id.raw(),
                expected: type_name::<T>(),
                actual: self.type_name,
            })
        }
    }
}

impl fmt::Debug for AnyEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyEntity")
            .field("id", &self.token.id)
            .field("type", &self.type_name)
            .finish()
    }
}

type RenderViewFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Type-erased strong handle to any [`Render`] view entity.
#[derive(Clone)]
pub struct AnyView {
    entity: AnyEntity,
    render_fn: RenderViewFn,
}

impl AnyView {
    /// Wrap a typed `Entity<V>` where `V: Render` as an [`AnyView`].
    pub fn new<V: Render + 'static>(entity: Entity<V>) -> Self {
        let cloned = entity.clone();
        let render_fn: RenderViewFn = Rc::new(move |window: &mut Window, app: &mut App| {
            cloned.update(app, |view, cx| view.render(window, cx).into_any_element())
        });
        Self {
            entity: entity.into_any(),
            render_fn,
        }
    }

    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }

    pub fn render(&self, window: &mut Window, app: &mut App) -> AnyElement {
        (self.render_fn)(window, app)
    }

    pub fn downcast<V: 'static>(&self) -> UiResult<Entity<V>> {
        self.entity.downcast::<V>()
    }
}

impl fmt::Debug for AnyView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyView")
            .field("entity", &self.entity)
            .finish()
    }
}

impl<V: Render + 'static> From<Entity<V>> for AnyView {
    fn from(entity: Entity<V>) -> Self {
        Self::new(entity)
    }
}

/// Handle returned by [`Context::observe`] and [`Context::subscribe`].
/// Dropping a `Subscription` without calling [`Subscription::detach`] cancels it.
#[must_use = "dropping a Subscription cancels it unless `.detach()` is called"]
pub struct Subscription {
    id: u64,
    cancelled: Rc<RefCell<HashSet<u64>>>,
    detached: bool,
}

impl Subscription {
    pub(crate) fn new(id: u64, cancelled: Rc<RefCell<HashSet<u64>>>) -> Self {
        Self {
            id,
            cancelled,
            detached: false,
        }
    }

    /// Keep the subscription active until either the observer or target entity drops.
    pub fn detach(mut self) {
        self.detached = true;
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if !self.detached {
            self.cancelled.borrow_mut().insert(self.id);
        }
    }
}
