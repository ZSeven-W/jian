use super::video_src::VideoSrc;
use crate::motion::MotionTrigger;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct VideoMeta {
    // Video URL, path or `data:` URL. Always written inline, so editors that
    // predate the segments below keep an embedded recording when re-saving.
    #[schemars(with = "String")]
    #[cfg_attr(feature = "export-ts", ts(as = "String"))]
    pub src: VideoSrc,
    #[serde(default, skip_serializing_if = "is_false")]
    pub autoplay: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub r#loop: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hold_last_frame: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub click_to_replay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_prompt: Option<String>,
    /// The parts of the recording that play, in timeline order and without
    /// overlap. Empty for a video that is only referenced, not edited.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<VideoSegment>,
    /// Length of the whole recording, which segments cannot reach past.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub source_duration_ms: u64,
    /// Whether the recording has sound.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_audio: bool,
    /// The motion clip whose clock the segments follow.
    #[serde(default = "mount", skip_serializing_if = "is_mount")]
    pub trigger: MotionTrigger,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_id: Option<String>,
}

/// One part of a recording placed on the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct VideoSegment {
    pub id: String,
    /// Where the part begins on the timeline.
    #[serde(default)]
    pub start_ms: u64,
    /// Where the part begins inside the recording.
    #[serde(default)]
    pub trim_start_ms: u64,
    pub duration_ms: u64,
    #[serde(default = "full_volume")]
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
}

impl VideoSegment {
    /// Timeline position at which the part ends.
    pub fn end_ms(&self) -> u64 {
        self.start_ms.saturating_add(self.duration_ms)
    }
}

/// Position inside the recording whose picture shows at `time_ms` on the
/// timeline: the first picture before the first part, and the last picture of
/// the preceding part in a gap or after the end. `None` without segments.
pub fn picture_position_ms(segments: &[VideoSegment], time_ms: f64) -> Option<f64> {
    let first = segments.first()?;
    let current = segments
        .iter()
        .take_while(|segment| segment.start_ms as f64 <= time_ms)
        .last();
    let Some(segment) = current else {
        return Some(first.trim_start_ms as f64);
    };
    let last_picture = segment.duration_ms.saturating_sub(1) as f64;
    let offset = (time_ms - segment.start_ms as f64).min(last_picture);
    Some(segment.trim_start_ms as f64 + offset)
}

fn is_false(value: &bool) -> bool {
    !value
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

fn full_volume() -> f32 {
    1.0
}

fn mount() -> MotionTrigger {
    MotionTrigger::Mount
}

fn is_mount(trigger: &MotionTrigger) -> bool {
    *trigger == MotionTrigger::Mount
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start_ms: u64, trim_start_ms: u64, duration_ms: u64) -> VideoSegment {
        VideoSegment {
            id: format!("s{start_ms}"),
            start_ms,
            trim_start_ms,
            duration_ms,
            volume: 1.0,
            muted: false,
        }
    }

    #[test]
    fn a_video_without_segments_keeps_its_original_bytes() {
        let json = r#"{"src":"https://example.com/a.mp4","autoplay":true}"#;
        let video: VideoMeta = serde_json::from_str(json).unwrap();
        assert!(video.segments.is_empty());
        assert_eq!(video.trigger, MotionTrigger::Mount);
        assert_eq!(serde_json::to_string(&video).unwrap(), json);
    }

    #[test]
    fn segments_round_trip_and_fill_in_defaults() {
        let json = r#"{"src":"data:video/mp4;base64,AA==","segments":[{"id":"a","durationMs":900}],
            "sourceDurationMs":2000,"hasAudio":true,"trigger":"manual","clipId":"intro"}"#;
        let video: VideoMeta = serde_json::from_str(json).unwrap();
        assert_eq!(video.segments[0].volume, 1.0);
        assert_eq!(video.segments[0].end_ms(), 900);
        assert_eq!(video.clip_id.as_deref(), Some("intro"));
        let again: VideoMeta =
            serde_json::from_str(&serde_json::to_string(&video).unwrap()).unwrap();
        assert_eq!(again, video);
    }

    #[test]
    fn picture_follows_parts_and_holds_in_gaps() {
        let parts = [segment(100, 1000, 500), segment(800, 3000, 200)];
        let at = |time| picture_position_ms(&parts, time).unwrap();
        assert_eq!(at(0.0), 1000.0);
        assert_eq!(at(100.0), 1000.0);
        assert_eq!(at(350.0), 1250.0);
        assert_eq!(at(700.0), 1499.0);
        assert_eq!(at(800.0), 3000.0);
        assert_eq!(at(5000.0), 3199.0);
        assert_eq!(picture_position_ms(&[], 0.0), None);
    }
}
