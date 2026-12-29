use super::ServiceError;
use async_trait::async_trait;

#[async_trait(?Send)]
pub trait ClipboardService {
    async fn read_text(&self) -> Result<String, ServiceError>;
    async fn write_text(&self, text: &str) -> Result<(), ServiceError>;

    /// Host-aware paste path with trusted interaction context. Embedded
    /// services keep their behavior through the default delegation; the
    /// desktop adapter overrides it to enforce user intent.
    async fn read_text_with_context(
        &self,
        _ctx: &crate::action::context::EffectRequestContext,
    ) -> Result<String, ServiceError> {
        self.read_text().await
    }

    async fn write_text_with_context(
        &self,
        _ctx: &crate::action::context::EffectRequestContext,
        text: &str,
    ) -> Result<(), ServiceError> {
        self.write_text(text).await
    }

    fn is_placeholder(&self) -> bool {
        false
    }
}
