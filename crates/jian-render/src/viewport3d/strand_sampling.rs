//! Extra coverage for explicit hair and fur geometry. The final image
//! quad is linearly sampled, so exact 2x dimensions average four texels
//! per pixel after the existing depth-tested multisample resolve.
//! All coordinates used for the camera, picking and UI stay unchanged.
pub(super) fn resolution(width: u32, height: u32, device_limit: u32, strands: bool) -> (u32, u32) {
    // Bound color + multisample + depth allocations per viewport. Never
    // undersample a large render just to fit the optional supersampling.
    let half = device_limit.min(4096) / 2;
    if strands
        && width <= half
        && height <= half
        && u64::from(width) * u64::from(height) <= 1_600_000
    {
        (width * 2, height * 2)
    } else {
        (width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::resolution;
    #[test]
    fn strand_sampling_is_opt_in_and_preserves_aspect() {
        assert_eq!(resolution(840, 1401, 8192, false), (840, 1401));
        assert_eq!(resolution(840, 1401, 8192, true), (1680, 2802));
        assert_eq!(resolution(1080, 1400, 4096, true), (2160, 2800));
        assert_eq!(resolution(1, 1, 4096, true), (2, 2));
    }
    #[test]
    fn strand_sampling_obeys_device_and_pixel_budgets() {
        assert_eq!(resolution(1080, 1400, 2048, true), (1080, 1400));
        assert_eq!(resolution(2049, 100, 8192, true), (2049, 100));
        assert_eq!(resolution(1601, 1000, 8192, true), (1601, 1000));
        assert_eq!(resolution(1600, 1000, 8192, true), (3200, 2000));
        assert_eq!(resolution(2136, 3288, 8192, true), (2136, 3288));
    }
}
