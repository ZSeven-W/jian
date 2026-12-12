//! Glyph atlas eviction never reuses a region the current frame already
//! handed out: sprites recorded earlier in the frame would otherwise sample
//! glyphs uploaded later into the same texels.

use jian_gpu::{GpuConfig, GpuContext};
use jian_render::{GlyphAndIconAtlas, RenderError, SpriteFormat};

const GLYPH: u32 = 254; // 256 px once padded, so the atlas holds an exact grid.

fn fill_frame(atlas: &mut GlyphAndIconAtlas, ctx: &GpuContext, first_key: u64) -> Vec<u64> {
    let pixels = vec![0xffu8; (GLYPH * GLYPH) as usize];
    let mut keys = Vec::new();
    let mut key = first_key;
    loop {
        match atlas.insert(
            ctx.queue(),
            SpriteFormat::AlphaR8,
            key,
            GLYPH,
            GLYPH,
            &pixels,
        ) {
            Ok(_) => keys.push(key),
            Err(RenderError::AtlasFull) => return keys,
            Err(err) => panic!("unexpected atlas error: {err:?}"),
        }
        key += 1;
    }
}

#[test]
fn full_atlas_keeps_this_frames_regions_and_recycles_older_ones() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let mut atlas = GlyphAndIconAtlas::new(ctx.device());
    atlas.begin_frame();

    let first = fill_frame(&mut atlas, &ctx, 0);
    let per_edge = (atlas.alpha_size() / (GLYPH + 2)) as usize;
    assert_eq!(
        first.len(),
        per_edge * per_edge,
        "atlas should fill exactly"
    );
    let before: Vec<_> = first
        .iter()
        .map(|&k| {
            atlas
                .get(SpriteFormat::AlphaR8, k)
                .expect("resident")
                .uv_rect
        })
        .collect();

    // Still the same frame: the overflow insert failed above and every
    // region recorded so far must keep its texels.
    let after: Vec<_> = first
        .iter()
        .map(|&k| {
            atlas
                .get(SpriteFormat::AlphaR8, k)
                .expect("still resident")
                .uv_rect
        })
        .collect();
    assert_eq!(before, after);

    // Next frame touches only half of them; the rest become reclaimable.
    atlas.begin_frame();
    let kept = &first[..first.len() / 2];
    for &k in kept {
        assert!(atlas.get(SpriteFormat::AlphaR8, k).is_some());
    }
    let second = fill_frame(&mut atlas, &ctx, 1_000_000);
    assert!(!second.is_empty(), "stale regions must be recycled");
    for &k in kept {
        assert!(
            atlas.get(SpriteFormat::AlphaR8, k).is_some(),
            "a region used this frame was evicted"
        );
    }
}
