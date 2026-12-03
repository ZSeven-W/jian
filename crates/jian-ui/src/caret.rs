//! Global 530ms text caret blink clock shared across `jian-ui`, `jian-kit`, and host event loops.
//!
//! Calling [`reset_caret_blink`] (automatically invoked by `Window::focus`,
//! `Window::dispatch_key_down`, and `Window::dispatch_mouse_down`) restarts the solid-on
//! phase so the caret stays visible immediately after any click, keystroke, or IME commit.

/// Standard caret blink half-period in milliseconds (530ms on, 530ms off).
pub const CARET_BLINK_INTERVAL_MS: u64 = 530;

#[cfg(not(target_arch = "wasm32"))]
mod clock {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::Instant;

    use super::CARET_BLINK_INTERVAL_MS;

    static EPOCH: OnceLock<Instant> = OnceLock::new();
    static LAST_ACTIVITY_MS: AtomicU64 = AtomicU64::new(0);

    fn now_ms() -> u64 {
        EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    pub fn reset() {
        LAST_ACTIVITY_MS.store(now_ms(), Ordering::Relaxed);
    }

    pub fn is_visible() -> bool {
        let now = now_ms();
        let last = LAST_ACTIVITY_MS.load(Ordering::Relaxed);
        let dt = now.saturating_sub(last);
        (dt / CARET_BLINK_INTERVAL_MS).is_multiple_of(2)
    }

    pub fn next_toggle_ms() -> u64 {
        let now = now_ms();
        let last = LAST_ACTIVITY_MS.load(Ordering::Relaxed);
        let dt = now.saturating_sub(last);
        let rem = CARET_BLINK_INTERVAL_MS - (dt % CARET_BLINK_INTERVAL_MS);
        rem.clamp(1, CARET_BLINK_INTERVAL_MS)
    }
}

/// Reset the caret blink phase so the caret remains solid for [`CARET_BLINK_INTERVAL_MS`].
pub fn reset_caret_blink() {
    #[cfg(not(target_arch = "wasm32"))]
    clock::reset();
}

/// Return whether text carets should currently be painted in the visible phase.
pub fn caret_blink_visible() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        clock::is_visible()
    }
    #[cfg(target_arch = "wasm32")]
    {
        true
    }
}

/// Remaining milliseconds (`1..=530`) until the next caret blink visibility toggle,
/// useful for host event loops scheduling `WaitUntil` wakeups.
pub fn caret_blink_next_toggle_ms() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        clock::next_toggle_ms()
    }
    #[cfg(target_arch = "wasm32")]
    {
        CARET_BLINK_INTERVAL_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_keeps_caret_visible_and_next_toggle_in_bounds() {
        reset_caret_blink();
        assert!(caret_blink_visible());
        let next = caret_blink_next_toggle_ms();
        assert!((1..=CARET_BLINK_INTERVAL_MS).contains(&next));
    }
}
