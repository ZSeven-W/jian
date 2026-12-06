//! `wgpu` error / device-lost callbacks feeding [`crate::GpuContext`]'s
//! loss flag, last-error slot and host notifier.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// How many uncaptured errors per device are echoed to stderr.
const MAX_REPORTED_ERRORS: u64 = 5;

/// Host callback run when the device is lost (see
/// [`crate::GpuContext::set_device_lost_notifier`]).
pub type DeviceLostNotifier = Arc<dyn Fn() + Send + Sync>;

/// Shared state the callbacks write into.
pub(crate) struct DeviceLossHooks<'a> {
    pub device_epoch: &'a Arc<AtomicU64>,
    pub device_lost: &'a Arc<AtomicBool>,
    pub last_error: &'a Arc<Mutex<Option<String>>>,
    pub notifier: &'a Arc<Mutex<Option<DeviceLostNotifier>>>,
}

/// Mark the context lost and notify the host — only while `epoch` is still
/// the context's current device generation, so a replaced device dropping
/// after recovery cannot flag its successor.
fn report_loss(
    device_epoch: &AtomicU64,
    epoch: u64,
    device_lost: &AtomicBool,
    notifier: &Mutex<Option<DeviceLostNotifier>>,
) {
    if device_epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    device_lost.store(true, Ordering::Release);
    let hook = notifier.lock().ok().and_then(|slot| slot.clone());
    if let Some(hook) = hook {
        hook();
    }
}

pub(crate) fn install_error_hooks(device: &wgpu::Device, hooks: &DeviceLossHooks<'_>, epoch: u64) {
    let epoch_cell = Arc::clone(hooks.device_epoch);
    let lost_flag = Arc::clone(hooks.device_lost);
    let err_slot = Arc::clone(hooks.last_error);
    let notifier = Arc::clone(hooks.notifier);
    let reported = Arc::new(AtomicU64::new(0));
    device.on_uncaptured_error(Arc::new(move |err| {
        // A validation error invalidates the whole submit, so the frame
        // silently comes out blank. Say so on stderr, a few times only.
        if reported.fetch_add(1, Ordering::Relaxed) < MAX_REPORTED_ERRORS {
            eprintln!("jian-gpu: uncaptured wgpu error: {err}");
        }
        if let Ok(mut guard) = err_slot.lock() {
            *guard = Some(err.to_string());
        }
        if matches!(
            err,
            wgpu::Error::Internal { .. } | wgpu::Error::OutOfMemory { .. }
        ) {
            report_loss(&epoch_cell, epoch, &lost_flag, &notifier);
        }
    }));

    let epoch_cell = Arc::clone(hooks.device_epoch);
    let lost_flag = Arc::clone(hooks.device_lost);
    let err_slot = Arc::clone(hooks.last_error);
    let notifier = Arc::clone(hooks.notifier);
    device.set_device_lost_callback(move |reason, message| {
        if epoch_cell.load(Ordering::Acquire) != epoch {
            return;
        }
        if let Ok(mut guard) = err_slot.lock() {
            *guard = Some(format!("{reason:?}: {message}"));
        }
        report_loss(&epoch_cell, epoch, &lost_flag, &notifier);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn notifier_counting(count: &Arc<AtomicUsize>) -> Arc<Mutex<Option<DeviceLostNotifier>>> {
        let count = Arc::clone(count);
        Arc::new(Mutex::new(Some(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }) as DeviceLostNotifier)))
    }

    #[test]
    fn current_generation_loss_flags_and_notifies() {
        let epoch = AtomicU64::new(3);
        let lost = AtomicBool::new(false);
        let count = Arc::new(AtomicUsize::new(0));
        report_loss(&epoch, 3, &lost, &notifier_counting(&count));
        assert!(lost.load(Ordering::SeqCst));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_replaced_device_cannot_flag_its_successor() {
        let epoch = AtomicU64::new(4);
        let lost = AtomicBool::new(false);
        let count = Arc::new(AtomicUsize::new(0));
        report_loss(&epoch, 3, &lost, &notifier_counting(&count));
        assert!(!lost.load(Ordering::SeqCst));
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn loss_without_a_notifier_still_flags() {
        let epoch = AtomicU64::new(1);
        let lost = AtomicBool::new(false);
        report_loss(&epoch, 1, &lost, &Mutex::new(None));
        assert!(lost.load(Ordering::SeqCst));
    }
}
