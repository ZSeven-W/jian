//! GPUI-style `App` typed entity arena, `Context<T>`, single-borrow lease guard,
//! `cx.defer(...)`, `notify`, `observe`, `emit`, and `subscribe`.

use std::any::{type_name, Any, TypeId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::action::{KeyBinding, Keymap};
use crate::entity_handle::EntityToken;
pub use crate::entity_handle::{AnyEntity, AnyView, Entity, EntityId, Subscription, WeakEntity};
use crate::error::{UiError, UiResult};
use crate::focus::FocusHandle;

static NEXT_SUBSCRIPTION_ID: AtomicU64 = AtomicU64::new(1);

struct EntitySlot {
    type_id: TypeId,
    type_name: &'static str,
    /// `None` while the entity is mutably leased on the call stack (single-borrow guard).
    value: Option<Box<dyn Any>>,
    revision: u64,
}

type DeferredCallback = Box<dyn FnOnce(&mut App)>;
type ObserverCallback = Box<dyn FnMut(&mut App) -> bool>;
type EventSubscriberCallback = Box<dyn FnMut(&dyn Any, &mut App) -> bool>;

struct ObserverEntry {
    subscription_id: u64,
    callback: ObserverCallback,
}

struct SubscriberEntry {
    subscription_id: u64,
    callback: EventSubscriberCallback,
}

struct PendingEvent {
    emitter: EntityId,
    event_type: TypeId,
    payload: Box<dyn Any>,
}

/// Root reactive state container owning all typed entities, deferred mutations,
/// observer/subscriber graphs, and the application [`Keymap`].
pub struct App {
    slots: HashMap<EntityId, EntitySlot>,
    dropped_queue: Rc<RefCell<Vec<EntityId>>>,
    cancelled_subscriptions: Rc<RefCell<HashSet<u64>>>,
    deferred: VecDeque<DeferredCallback>,
    notified: VecDeque<EntityId>,
    notified_set: HashSet<EntityId>,
    pending_events: VecDeque<PendingEvent>,
    observers: HashMap<EntityId, Vec<ObserverEntry>>,
    subscribers: HashMap<(EntityId, TypeId), Vec<SubscriberEntry>>,
    dirty_entities: HashSet<EntityId>,
    keymap: Keymap,
    effect_depth: usize,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            slots: HashMap::new(),
            dropped_queue: Rc::new(RefCell::new(Vec::new())),
            cancelled_subscriptions: Rc::new(RefCell::new(HashSet::new())),
            deferred: VecDeque::new(),
            notified: VecDeque::new(),
            notified_set: HashSet::new(),
            pending_events: VecDeque::new(),
            observers: HashMap::new(),
            subscribers: HashMap::new(),
            dirty_entities: HashSet::new(),
            keymap: Keymap::new(),
            effect_depth: 0,
        }
    }

    /// Allocate a new typed [`Entity<T>`] inside the arena.
    pub fn new_entity<T: 'static>(
        &mut self,
        build: impl FnOnce(&mut Context<T>) -> T,
    ) -> Entity<T> {
        self.reap_dropped();
        let id = EntityId::next();
        let token = Rc::new(EntityToken {
            id,
            dropped_queue: Rc::clone(&self.dropped_queue),
        });
        let entity = Entity {
            token,
            _marker: PhantomData,
        };
        // Reserve slot as leased during construction so any accidental self-update panics clearly.
        self.slots.insert(
            id,
            EntitySlot {
                type_id: TypeId::of::<T>(),
                type_name: type_name::<T>(),
                value: None,
                revision: 1,
            },
        );
        let value = {
            let mut cx = Context {
                app: self,
                entity: entity.clone(),
            };
            build(&mut cx)
        };
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.value = Some(Box::new(value));
        }
        self.dirty_entities.insert(id);
        entity
    }

    /// Number of live entities currently stored in the arena (after reaping dropped handles).
    pub fn entity_count(&mut self) -> usize {
        self.reap_dropped();
        self.slots.len()
    }

    /// Monotonic notification revision for an entity (`0` if not found).
    pub fn entity_revision(&self, id: EntityId) -> u64 {
        self.slots.get(&id).map_or(0, |s| s.revision)
    }

    /// Returns `true` if any entity has called `cx.notify()` since the last `take_dirty_entities`.
    pub fn has_dirty_entities(&self) -> bool {
        !self.dirty_entities.is_empty()
    }

    /// Drain the set of entities notified since the previous frame.
    pub fn take_dirty_entities(&mut self) -> HashSet<EntityId> {
        std::mem::take(&mut self.dirty_entities)
    }

    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    pub fn keymap_mut(&mut self) -> &mut Keymap {
        &mut self.keymap
    }

    pub fn bind_keys(&mut self, bindings: impl IntoIterator<Item = KeyBinding>) {
        self.keymap.bind(bindings);
    }

    /// Enqueue a deferred mutation to execute after the current entity lease unwinds.
    pub fn defer(&mut self, f: impl FnOnce(&mut App) + 'static) {
        self.deferred.push_back(Box::new(f));
    }

    /// Mark an entity as dirty and schedule its observers to run on [`App::flush_effects`].
    pub fn notify(&mut self, id: EntityId) {
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.revision = slot.revision.saturating_add(1);
        }
        self.dirty_entities.insert(id);
        if self.notified_set.insert(id) {
            self.notified.push_back(id);
        }
    }

    /// Flush all queued deferred callbacks, entity notifications, and emitted events.
    pub fn flush_effects(&mut self) {
        if self.effect_depth > 0 {
            return;
        }
        self.effect_depth += 1;
        const MAX_EFFECT_WAVES: usize = 64;
        for _ in 0..MAX_EFFECT_WAVES {
            self.reap_dropped();
            self.prune_cancelled_subscriptions();

            let mut progressed = false;

            while let Some(callback) = self.deferred.pop_front() {
                progressed = true;
                callback(self);
            }

            while let Some(event) = self.pending_events.pop_front() {
                progressed = true;
                let key = (event.emitter, event.event_type);
                if let Some(mut entries) = self.subscribers.remove(&key) {
                    entries.retain_mut(|entry| {
                        if self
                            .cancelled_subscriptions
                            .borrow()
                            .contains(&entry.subscription_id)
                        {
                            return false;
                        }
                        (entry.callback)(event.payload.as_ref(), self)
                    });
                    if !entries.is_empty() {
                        self.subscribers.entry(key).or_default().extend(entries);
                    }
                }
            }

            while let Some(entity_id) = self.notified.pop_front() {
                self.notified_set.remove(&entity_id);
                if let Some(mut entries) = self.observers.remove(&entity_id) {
                    progressed = true;
                    entries.retain_mut(|entry| {
                        if self
                            .cancelled_subscriptions
                            .borrow()
                            .contains(&entry.subscription_id)
                        {
                            return false;
                        }
                        (entry.callback)(self)
                    });
                    if !entries.is_empty() {
                        self.observers.entry(entity_id).or_default().extend(entries);
                    }
                }
            }

            if !progressed {
                break;
            }
        }
        self.reap_dropped();
        self.effect_depth -= 1;
    }

    /// Reap slots whose last strong [`Entity<T>`] handle has been dropped.
    pub fn reap_dropped(&mut self) {
        let dropped: Vec<EntityId> = self.dropped_queue.borrow_mut().drain(..).collect();
        for id in dropped {
            self.slots.remove(&id);
            self.observers.remove(&id);
            self.subscribers.retain(|(emitter, _), _| *emitter != id);
            self.dirty_entities.remove(&id);
        }
    }

    fn prune_cancelled_subscriptions(&mut self) {
        let cancelled: HashSet<u64> = self.cancelled_subscriptions.borrow_mut().drain().collect();
        if cancelled.is_empty() {
            return;
        }
        for list in self.observers.values_mut() {
            list.retain(|entry| !cancelled.contains(&entry.subscription_id));
        }
        for list in self.subscribers.values_mut() {
            list.retain(|entry| !cancelled.contains(&entry.subscription_id));
        }
    }

    pub(crate) fn try_read_entity<T: 'static>(&self, id: EntityId) -> UiResult<&T> {
        let Some(slot) = self.slots.get(&id) else {
            return Err(UiError::EntityNotFound {
                id: id.raw(),
                type_name: type_name::<T>(),
            });
        };
        if slot.type_id != TypeId::of::<T>() {
            return Err(UiError::EntityTypeMismatch {
                id: id.raw(),
                expected: type_name::<T>(),
                actual: slot.type_name,
            });
        }
        let Some(boxed) = slot.value.as_ref() else {
            return Err(UiError::ReentrantEntityBorrow {
                id: id.raw(),
                type_name: slot.type_name,
            });
        };
        boxed
            .downcast_ref::<T>()
            .ok_or(UiError::EntityTypeMismatch {
                id: id.raw(),
                expected: type_name::<T>(),
                actual: slot.type_name,
            })
    }

    pub(crate) fn try_update_entity<T: 'static, R>(
        &mut self,
        entity: Entity<T>,
        f: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> UiResult<R> {
        let id = entity.entity_id();
        let boxed = {
            let Some(slot) = self.slots.get_mut(&id) else {
                return Err(UiError::EntityNotFound {
                    id: id.raw(),
                    type_name: type_name::<T>(),
                });
            };
            if slot.type_id != TypeId::of::<T>() {
                return Err(UiError::EntityTypeMismatch {
                    id: id.raw(),
                    expected: type_name::<T>(),
                    actual: slot.type_name,
                });
            }
            match slot.value.take() {
                Some(val) => val,
                None => {
                    return Err(UiError::ReentrantEntityBorrow {
                        id: id.raw(),
                        type_name: slot.type_name,
                    });
                }
            }
        };

        let typed = boxed.downcast::<T>().map_err(|original| {
            if let Some(slot) = self.slots.get_mut(&id) {
                slot.value = Some(original);
            }
            UiError::EntityTypeMismatch {
                id: id.raw(),
                expected: type_name::<T>(),
                actual: type_name::<T>(),
            }
        })?;

        struct RestoreGuard<'a, T: 'static> {
            app: &'a mut App,
            id: EntityId,
            value: Option<Box<T>>,
        }
        impl<T: 'static> Drop for RestoreGuard<'_, T> {
            fn drop(&mut self) {
                if let Some(val) = self.value.take() {
                    if let Some(slot) = self.app.slots.get_mut(&self.id) {
                        slot.value = Some(val);
                    }
                }
            }
        }

        let result = {
            let mut guard = RestoreGuard {
                app: self,
                id,
                value: Some(typed),
            };
            let value_ref: &mut T = guard.value.as_mut().expect("leased entity value present");
            // SAFETY: `value_ref` points to a heap allocation inside `guard.value`
            // (`Box<T>`), disjoint from `guard.app` (`App`). The slot in `guard.app`
            // holds `None` for the entire duration of `f`, so no second reference to
            // this `T` can ever be created through `cx`.
            let value_ptr: *mut T = value_ref;
            let mut cx = Context {
                app: guard.app,
                entity: entity.clone(),
            };
            // SAFETY: `value_ptr` remains valid and uniquely aliased until `guard` drops.
            f(unsafe { &mut *value_ptr }, &mut cx)
        };

        self.flush_effects();
        Ok(result)
    }

    pub(crate) fn add_observer<O: 'static, T: 'static>(
        &mut self,
        observer: WeakEntity<O>,
        observed: &Entity<T>,
        mut f: impl FnMut(&mut O, Entity<T>, &mut Context<O>) + 'static,
    ) -> Subscription {
        let sub_id = NEXT_SUBSCRIPTION_ID.fetch_add(1, Ordering::Relaxed);
        let observed_weak = observed.downgrade();
        let entry = ObserverEntry {
            subscription_id: sub_id,
            callback: Box::new(move |app: &mut App| {
                let (Some(obs_entity), Some(target_entity)) =
                    (observer.upgrade(), observed_weak.upgrade())
                else {
                    return false;
                };
                let _ = obs_entity.try_update(app, |state, cx| {
                    f(state, target_entity, cx);
                });
                true
            }),
        };
        self.observers
            .entry(observed.entity_id())
            .or_default()
            .push(entry);
        Subscription::new(sub_id, Rc::clone(&self.cancelled_subscriptions))
    }

    pub(crate) fn add_subscriber<O: 'static, T: 'static, E: 'static>(
        &mut self,
        subscriber: WeakEntity<O>,
        emitter: &Entity<T>,
        mut f: impl FnMut(&mut O, Entity<T>, &E, &mut Context<O>) + 'static,
    ) -> Subscription {
        let sub_id = NEXT_SUBSCRIPTION_ID.fetch_add(1, Ordering::Relaxed);
        let emitter_weak = emitter.downgrade();
        let entry = SubscriberEntry {
            subscription_id: sub_id,
            callback: Box::new(move |event_any: &dyn Any, app: &mut App| {
                let (Some(sub_entity), Some(emit_entity)) =
                    (subscriber.upgrade(), emitter_weak.upgrade())
                else {
                    return false;
                };
                if let Some(event) = event_any.downcast_ref::<E>() {
                    let _ = sub_entity.try_update(app, |state, cx| {
                        f(state, emit_entity, event, cx);
                    });
                }
                true
            }),
        };
        self.subscribers
            .entry((emitter.entity_id(), TypeId::of::<E>()))
            .or_default()
            .push(entry);
        Subscription::new(sub_id, Rc::clone(&self.cancelled_subscriptions))
    }

    pub(crate) fn emit_event<E: 'static>(&mut self, emitter: EntityId, event: E) {
        self.pending_events.push_back(PendingEvent {
            emitter,
            event_type: TypeId::of::<E>(),
            payload: Box::new(event),
        });
    }
}

/// Entity-scoped context handed to [`Entity::update`] and [`crate::Render::render`].
pub struct Context<'a, T: 'static> {
    app: &'a mut App,
    entity: Entity<T>,
}

impl<'a, T: 'static> Context<'a, T> {
    pub fn entity(&self) -> Entity<T> {
        self.entity.clone()
    }

    pub fn weak_entity(&self) -> WeakEntity<T> {
        self.entity.downgrade()
    }

    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }

    pub fn app(&self) -> &App {
        self.app
    }

    pub fn app_mut(&mut self) -> &mut App {
        self.app
    }

    pub fn focus_handle(&self) -> FocusHandle {
        FocusHandle::new()
    }

    pub fn new_entity<U: 'static>(
        &mut self,
        build: impl FnOnce(&mut Context<U>) -> U,
    ) -> Entity<U> {
        self.app.new_entity(build)
    }

    pub fn read_entity<U: 'static>(&self, entity: &Entity<U>) -> &U {
        entity.read(self.app)
    }

    pub fn update_entity<U: 'static, R>(
        &mut self,
        entity: &Entity<U>,
        f: impl FnOnce(&mut U, &mut Context<U>) -> R,
    ) -> R {
        entity.update(self.app, f)
    }

    pub fn notify(&mut self) {
        self.app.notify(self.entity.entity_id());
    }

    pub fn emit<E: 'static>(&mut self, event: E) {
        self.app.emit_event(self.entity.entity_id(), event);
    }

    /// Schedule a deferred mutation on this entity to run after the current lease unwinds (spec §5.3).
    pub fn defer(&mut self, f: impl FnOnce(&mut T, &mut Context<T>) + 'static) {
        let weak = self.entity.downgrade();
        self.app.defer(move |app| {
            let _ = weak.update(app, f);
        });
    }

    pub fn observe<U: 'static>(
        &mut self,
        other: &Entity<U>,
        f: impl FnMut(&mut T, Entity<U>, &mut Context<T>) + 'static,
    ) -> Subscription {
        let weak = self.entity.downgrade();
        self.app.add_observer(weak, other, f)
    }

    pub fn subscribe<U: 'static, E: 'static>(
        &mut self,
        other: &Entity<U>,
        f: impl FnMut(&mut T, Entity<U>, &E, &mut Context<T>) + 'static,
    ) -> Subscription {
        let weak = self.entity.downgrade();
        self.app.add_subscriber(weak, other, f)
    }
}
