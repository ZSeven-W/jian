//! Thread-affinity handle wrapper and viewport validation for `JianEngine`.

use crate::error::{FfiError, FfiResult};
use crate::lifecycle::Lifecycle;
use crate::JianStatus;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread::ThreadId;

const MAX_PHYSICAL_AXIS: u32 = 16_384;
const MAX_PHYSICAL_AREA: u64 = 33_554_432;

pub struct JianEngine {
    owner: ThreadId,
    in_call: Cell<bool>,
    poisoned: Cell<bool>,
    last_error: RefCell<String>,
    lifecycle: UnsafeCell<Lifecycle>,
}

impl JianEngine {
    pub(crate) fn new(lifecycle: Lifecycle) -> Self {
        Self {
            owner: std::thread::current().id(),
            in_call: Cell::new(false),
            poisoned: Cell::new(false),
            last_error: RefCell::new(String::new()),
            lifecycle: UnsafeCell::new(lifecycle),
        }
    }

    pub(crate) fn error(&self) -> String {
        self.last_error.borrow().clone()
    }
}

pub(crate) unsafe fn call_engine(
    pointer: *mut JianEngine,
    call: impl FnOnce(&mut Lifecycle) -> FfiResult<()>,
) -> JianStatus {
    if pointer.is_null() {
        return JianStatus::InvalidArg;
    }
    let engine = unsafe { &*pointer };
    if engine.owner != std::thread::current().id() || engine.in_call.get() {
        return JianStatus::WrongThread;
    }
    if engine.poisoned.get() {
        return JianStatus::Poisoned;
    }
    engine.in_call.set(true);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let lifecycle = unsafe { &mut *engine.lifecycle.get() };
        let ime_observation = lifecycle.begin_ime_observation();
        let result = call(lifecycle);
        lifecycle.finish_ime_observation(ime_observation);
        let capabilities = lifecycle.capabilities.clone();
        capabilities.emit_callbacks(lifecycle);
        if let Err(error) = &result {
            lifecycle.emit_call_error(error);
        }
        lifecycle.emit_runtime_diagnostics();
        result
    }));
    engine.in_call.set(false);
    match outcome {
        Ok(Ok(())) => JianStatus::Ok,
        Ok(Err(error)) => {
            *engine.last_error.borrow_mut() = error.message;
            error.status
        }
        Err(_) => {
            engine.poisoned.set(true);
            *engine.last_error.borrow_mut() = "panic crossed the Jian ABI boundary".to_owned();
            JianStatus::Poisoned
        }
    }
}

pub(crate) unsafe fn destroy_engine(pointer: *mut JianEngine) -> JianStatus {
    if pointer.is_null() {
        return JianStatus::InvalidArg;
    }
    let engine = unsafe { &*pointer };
    if engine.owner != std::thread::current().id() || engine.in_call.get() {
        return JianStatus::WrongThread;
    }
    engine.in_call.set(true);
    let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
        let lifecycle = &mut *engine.lifecycle.get();
        lifecycle.runtime.cancel_all_tasks();
        lifecycle.capabilities.cancel_all();
        let capabilities = lifecycle.capabilities.clone();
        capabilities.emit_callbacks(lifecycle);
        drop(Box::from_raw(pointer));
    }));
    match outcome {
        Ok(()) => JianStatus::Ok,
        Err(_) => JianStatus::Poisoned,
    }
}

pub(crate) fn layout_error(error: jian_core::error::CoreError) -> FfiError {
    FfiError::new(JianStatus::LayoutError, format!("layout failed: {error}"))
}

pub(crate) fn validate_viewport(width: f32, height: f32, dpr: f32) -> FfiResult<(u32, u32)> {
    if !width.is_finite() || width <= 0.0 {
        return Err(FfiError::invalid("width must be finite and positive"));
    }
    if !height.is_finite() || height <= 0.0 {
        return Err(FfiError::invalid("height must be finite and positive"));
    }
    if !dpr.is_finite() || dpr <= 0.0 || dpr > 16.0 {
        return Err(FfiError::invalid("dpr must be finite and in (0, 16]"));
    }
    let physical_width = (f64::from(width) * f64::from(dpr)).round();
    let physical_height = (f64::from(height) * f64::from(dpr)).round();
    if !(1.0..=f64::from(MAX_PHYSICAL_AXIS)).contains(&physical_width)
        || !(1.0..=f64::from(MAX_PHYSICAL_AXIS)).contains(&physical_height)
    {
        return Err(FfiError::invalid("physical dimensions are out of range"));
    }
    let width = physical_width as u32;
    let height = physical_height as u32;
    let area = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| FfiError::invalid("physical area overflowed"))?;
    if area > MAX_PHYSICAL_AREA {
        return Err(FfiError::invalid("physical area exceeds the limit"));
    }
    Ok((width, height))
}

pub(crate) fn scale_pair(first: &mut f32, second: &mut f32, extent: f32) {
    let sum = *first + *second;
    if sum > extent && sum > 0.0 {
        let factor = extent / sum;
        *first *= factor;
        *second *= factor;
    }
}
