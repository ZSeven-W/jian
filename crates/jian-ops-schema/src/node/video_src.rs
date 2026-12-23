//! Reference-counted video source string.
//!
//! An embedded recording is a `data:` URL of tens of megabytes. Sharing it
//! keeps document clones, undo snapshots and scene rebuilds from copying it,
//! as [`ImageSrc`](super::image_src::ImageSrc) does for pictures. Unlike a
//! picture it never moves to the document's image table: readers that predate
//! embedded video would not resolve the reference and would lose the data.

use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct VideoSrc(Arc<str>);

impl VideoSrc {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The shared allocation, without copying the payload.
    pub fn as_arc(&self) -> Arc<str> {
        Arc::clone(&self.0)
    }
}

impl PartialEq for VideoSrc {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Eq for VideoSrc {}

impl PartialEq<str> for VideoSrc {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for VideoSrc {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl std::ops::Deref for VideoSrc {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for VideoSrc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for VideoSrc {
    fn from(source: String) -> Self {
        Self(Arc::from(source))
    }
}

impl From<&str> for VideoSrc {
    fn from(source: &str) -> Self {
        Self(Arc::from(source))
    }
}

impl From<Arc<str>> for VideoSrc {
    fn from(source: Arc<str>) -> Self {
        Self(source)
    }
}

impl serde::Serialize for VideoSrc {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for VideoSrc {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_recording_stays_inline_while_images_move_to_the_table() {
        let payload = format!("data:video/mp4;base64,{}", "A".repeat(8192));
        let source = VideoSrc::from(payload.as_str());
        let thumbnails = crate::image_thumbs::ImageThumbSnapshot::default();
        let json = crate::image_table::with_save_scope(&thumbnails, |_| {
            serde_json::to_string(&source).unwrap()
        });
        assert_eq!(json, format!("\"{payload}\""));
    }

    #[test]
    fn clones_share_one_allocation() {
        let source = VideoSrc::from("data:video/mp4;base64,AA==");
        assert!(Arc::ptr_eq(&source.as_arc(), &source.clone().as_arc()));
    }
}
