//! Easing and timing helpers for the Liquid Glass mobile demo: every motion
//! is a pure function of the demo time, so recordings are frame-exact.

/// Cubic ease-in-out on `0..=1`.
pub fn ease_in_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// Ease-out that overshoots a little before settling, like a glass lens.
pub fn ease_out_back(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let c1 = 1.4;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

/// Ramp from 0 to 1 over `[start, start + dur]`, eased in and out.
pub fn ramp(t: f32, start: f32, dur: f32) -> f32 {
    ease_in_out((t - start) / dur.max(1e-3))
}

/// Ramp from 0 to 1 over `[start, start + dur]` that overshoots on arrival.
pub fn spring(t: f32, start: f32, dur: f32) -> f32 {
    if t <= start {
        0.0
    } else {
        ease_out_back((t - start) / dur.max(1e-3))
    }
}

/// A press: swells to 1 over `rise`, then settles back to 0 over `fall`.
pub fn press(t: f32, at: f32, rise: f32, fall: f32) -> f32 {
    if t < at || t > at + rise + fall {
        0.0
    } else if t < at + rise {
        ease_in_out((t - at) / rise)
    } else {
        1.0 - ease_in_out((t - at - rise) / fall)
    }
}

/// Linear interpolation.
pub fn lerp(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

/// Scroll position of a page that dwells on `stops` (scroll offsets, in
/// order), arriving at stop `i` at `starts[i]` after `travel` seconds of
/// easing from the previous one. Before the first start it rests on the first.
pub fn dwell_scroll(t: f32, stops: &[f32], starts: &[f32], travel: f32) -> f32 {
    let Some(&first) = stops.first() else {
        return 0.0;
    };
    let mut y = first;
    for (i, (&stop, &start)) in stops.iter().zip(starts).enumerate().skip(1) {
        if t < start - travel {
            break;
        }
        y = lerp(
            stops[i - 1],
            stop,
            ease_in_out((t - (start - travel)) / travel),
        );
    }
    y
}

/// A damped jelly wobble set off at `at`: 1 at the start, oscillating at
/// `freq` Hz and dying away at `damp` per second. 0 before `at`.
pub fn wobble(t: f32, at: f32, freq: f32, damp: f32) -> f32 {
    if t < at {
        return 0.0;
    }
    let x = t - at;
    (-damp * x).exp() * (std::f32::consts::TAU * freq * x).cos()
}

/// Rate of change of `f` at `t`, per second.
pub fn velocity(f: impl Fn(f32) -> f32, t: f32) -> f32 {
    let h = 1.0 / 240.0;
    (f(t + h) - f(t - h)) / (2.0 * h)
}

/// Squash and stretch of a glass body moving at `speed` px/s: how much
/// longer it gets along the motion and how much thinner across it.
pub fn squash(speed: f32, k: f32) -> (f32, f32) {
    let s = (speed.abs() * k).min(0.55);
    (1.0 + s, 1.0 / (1.0 + s * 0.55))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_dwells_on_each_stop_and_eases_between() {
        let (stops, starts) = ([0.0, 300.0, 600.0], [0.0, 2.0, 4.0]);
        assert_eq!(dwell_scroll(0.5, &stops, &starts, 0.5), 0.0);
        assert_eq!(dwell_scroll(1.4, &stops, &starts, 0.5), 0.0);
        let mid = dwell_scroll(1.75, &stops, &starts, 0.5);
        assert!(mid > 100.0 && mid < 200.0, "{mid}");
        assert_eq!(dwell_scroll(2.5, &stops, &starts, 0.5), 300.0);
        assert_eq!(dwell_scroll(9.0, &stops, &starts, 0.5), 600.0);
    }

    #[test]
    fn a_press_swells_and_settles() {
        assert_eq!(press(0.9, 1.0, 0.2, 0.3), 0.0);
        assert!((press(1.2, 1.0, 0.2, 0.3) - 1.0).abs() < 1e-3);
        assert_eq!(press(1.6, 1.0, 0.2, 0.3), 0.0);
    }

    #[test]
    fn glass_stretches_with_speed_and_jelly_dies_down() {
        assert_eq!(squash(0.0, 0.001), (1.0, 1.0));
        let (along, across) = squash(400.0, 0.001);
        assert!(along > 1.3 && across < 1.0);
        assert!((wobble(0.0, 0.0, 3.0, 6.0) - 1.0).abs() < 1e-6);
        assert!(wobble(1.5, 0.0, 3.0, 6.0).abs() < 0.01);
        assert!((velocity(|t| 3.0 * t, 1.0) - 3.0).abs() < 1e-2);
    }

    #[test]
    fn eases_start_and_end_where_they_should() {
        for f in [ease_in_out, ease_out_back] {
            assert!(f(0.0).abs() < 1e-6);
            assert!((f(1.0) - 1.0).abs() < 1e-6);
        }
        assert!(ease_out_back(0.7) > 1.0, "overshoots");
    }
}
