//! Native Android `accesskit_android` integration behind `feature = "android"`.
//!
//! ## Crates.io Compatibility Evaluation (`accesskit 0.24`)
//! - `accesskit_android 0.7.5` depends on `accesskit ^0.24.1`,
//!   `accesskit_consumer ^0.38.0`, `jni ^0.21.1`, and `log ^0.4.17`
//!   (`rust-version = 1.85`), matching our workspace `accesskit 0.24`,
//!   `accesskit_macos 0.26` (`accesskit_consumer 0.38`), and `op-engine-jni`
//!   (`jni 0.21`) with zero version conflicts and zero C/C++ dependencies.
//! - `accesskit_android 0.8.0` through `0.9.1` require `accesskit ^0.25` and
//!   `accesskit_consumer ^0.39`, which are incompatible with workspace
//!   `accesskit 0.24`.
//!
//! When compiled on `target_os = "android"` with `--features android`, this
//! module exposes `AndroidAccessKitBridge` and re-exports `accesskit_android`
//! directly. For host-testable TalkBack virtual-view diffing across every
//! platform, use [`crate::AndroidAccessibilityAdapter`].

/// Crates.io `accesskit_android` version integrated for workspace `accesskit 0.24`.
pub const ACCESSKIT_ANDROID_CRATE_VERSION: &str = "0.7.5";

/// `accesskit` version requirement of `accesskit_android 0.7.5`.
pub const ACCESSKIT_ANDROID_ACCESSKIT_REQ: &str = "^0.24.1";

/// `jni` version requirement of `accesskit_android 0.7.5`.
pub const ACCESSKIT_ANDROID_JNI_REQ: &str = "^0.21.1";

/// Returns `true` when compiled on Android with the `android` Cargo feature.
pub const fn is_accesskit_android_compiled() -> bool {
    cfg!(all(target_os = "android", feature = "android"))
}

#[cfg(all(target_os = "android", feature = "android"))]
mod native {
    pub use accesskit_android::{jni, Adapter, InjectingAdapter, PlatformAction, QueuedEvents};

    use accesskit::{ActionHandler, ActivationHandler, TreeUpdate};
    use jni::objects::JObject;
    use jni::sys::{jfloat, jint};
    use jni::JNIEnv;

    /// Thin Jian wrapper around [`accesskit_android::Adapter`] for Android
    /// `AccessibilityNodeProvider` JNI hosts.
    pub struct AndroidAccessKitBridge {
        adapter: Adapter,
    }

    impl AndroidAccessKitBridge {
        /// Create a new idle `accesskit_android::Adapter`.
        pub fn new() -> Self {
            Self {
                adapter: Adapter::default(),
            }
        }

        /// Apply an incremental [`TreeUpdate`] when TalkBack is active, returning
        /// queued Android `AccessibilityEvent`s ready for `QueuedEvents::raise`.
        pub fn update_if_active(
            &mut self,
            updater: impl FnOnce() -> TreeUpdate,
        ) -> Option<QueuedEvents> {
            self.adapter.update_if_active(updater)
        }

        /// Forward `AccessibilityNodeProvider.createAccessibilityNodeInfo(virtualViewId)`.
        pub fn create_accessibility_node_info<'local>(
            &mut self,
            activation_handler: &mut impl ActivationHandler,
            env: &mut JNIEnv<'local>,
            host: &JObject<'local>,
            virtual_view_id: jint,
        ) -> JObject<'local> {
            self.adapter.create_accessibility_node_info(
                activation_handler,
                env,
                host,
                virtual_view_id,
            )
        }

        /// Forward `AccessibilityNodeProvider.findFocus(focusType)`.
        pub fn find_focus<'local>(
            &mut self,
            activation_handler: &mut impl ActivationHandler,
            env: &mut JNIEnv<'local>,
            host: &JObject<'local>,
            focus_type: jint,
        ) -> JObject<'local> {
            self.adapter
                .find_focus(activation_handler, env, host, focus_type)
        }

        /// Forward `AccessibilityNodeProvider.performAction(virtualViewId, action, args)`.
        pub fn perform_action(
            &mut self,
            action_handler: &mut impl ActionHandler,
            virtual_view_id: jint,
            action: &PlatformAction,
        ) -> Option<QueuedEvents> {
            self.adapter
                .perform_action(action_handler, virtual_view_id, action)
        }

        /// Forward Explore-by-Touch `View.onHoverEvent` coordinates.
        pub fn on_hover_event(
            &mut self,
            activation_handler: &mut impl ActivationHandler,
            action: jint,
            x: jfloat,
            y: jfloat,
        ) -> Option<QueuedEvents> {
            self.adapter
                .on_hover_event(activation_handler, action, x, y)
        }

        /// Borrow the underlying [`accesskit_android::Adapter`].
        pub fn inner(&self) -> &Adapter {
            &self.adapter
        }

        /// Mutably borrow the underlying [`accesskit_android::Adapter`].
        pub fn inner_mut(&mut self) -> &mut Adapter {
            &mut self.adapter
        }
    }

    impl Default for AndroidAccessKitBridge {
        fn default() -> Self {
            Self::new()
        }
    }
}

#[cfg(all(target_os = "android", feature = "android"))]
pub use native::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_expected_accesskit_android_compatibility_metadata() {
        assert_eq!(ACCESSKIT_ANDROID_CRATE_VERSION, "0.7.5");
        assert_eq!(ACCESSKIT_ANDROID_ACCESSKIT_REQ, "^0.24.1");
        assert_eq!(ACCESSKIT_ANDROID_JNI_REQ, "^0.21.1");
        assert_eq!(
            is_accesskit_android_compiled(),
            cfg!(all(target_os = "android", feature = "android"))
        );
    }
}
