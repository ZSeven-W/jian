//! Borrow the host while the inspected frame is valid. Consuming the
//! inspection prevents accidentally reusing hitboxes after a mutation.
use super::{Inspection, TargetError, TestAppContext};

pub struct LiveInspection<'a> {
    cx: &'a mut TestAppContext,
    tree: Inspection,
}

impl TestAppContext {
    /// Inspect and act against the same freshly rendered frame.
    pub fn inspect_live(&mut self) -> Result<LiveInspection<'_>, TargetError> {
        self.inspect_live_matching(|_, _| true)
    }

    /// Avoid building hit paths for controls outside a declared agent surface.
    /// The full hitbox list is still used for occlusion and click validation.
    pub fn inspect_live_matching(
        &mut self,
        include: impl Fn(&str, Option<crate::AgentHint>) -> bool,
    ) -> Result<LiveInspection<'_>, TargetError> {
        let (frame, index) = self.indexed_frame()?;
        let tree = self.inspect_matching(frame, &index, include);
        Ok(LiveInspection { cx: self, tree })
    }
}

impl LiveInspection<'_> {
    pub fn tree(&self) -> &Inspection {
        &self.tree
    }
    /// Run one checked click against the inspected control. No intervening
    /// frame is rendered between validation and input dispatch.
    pub fn click(self, key: u64) -> Result<(), TargetError> {
        let mut controls = self.tree.controls.iter().filter(|c| c.key == key);
        let target = controls
            .next()
            .ok_or_else(|| TargetError::Missing(key.to_string()))?;
        if controls.next().is_some() {
            return Err(TargetError::Ambiguous(key.to_string()));
        }
        self.cx.activate_control(target).map(|_| ())
    }

    /// Commit only to the same visible, focused native field.
    pub fn commit(self, key: u64, text: &str) -> bool {
        let mut matches = self.tree.controls.iter().filter(|c| c.key == key);
        let Some(c) = matches.next() else {
            return false;
        };
        if matches.next().is_some()
            || c.embedded
            || !c.focused
            || c.disabled
            || !c.visible
            || c.blocker.is_some()
            || !self.cx.window.wants_text_input()
        {
            return false;
        }
        self.cx.text_input(text)
    }
}
