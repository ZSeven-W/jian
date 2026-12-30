//! Batch neighboring backgrounds without reordering overlapping pixels.
//! Alternating backgrounds and labels are common in lists, toolbars and grids.
use crate::flush::PendingDraw;
use crate::pipelines::{SdfQuadInstance, SpriteInstance};
use crate::renderer_prep::push_sdf_quad_cmd;
use crate::types::Affine2D;

// Bound the work per rectangle, including long paragraphs and very dense grids.
const MAX_LOOKBACK: usize = 64;

pub(super) fn push_quad(
    pending: &mut Vec<PendingDraw>,
    quad: SdfQuadInstance,
    transform: Affine2D,
) {
    // Only cross the immediately preceding sprite run. Layer, scissor, path
    // and stencil boundaries therefore always retain their original order.
    if let [.., PendingDraw::SdfQuads(rects), PendingDraw::Sprites(sprites)] =
        pending.as_mut_slice()
    {
        if rects.last().is_some_and(|prev| prev.ids == quad.ids)
            && can_cross(&quad, transform, sprites)
        {
            rects.push(quad);
            return;
        }
    }
    push_sdf_quad_cmd(pending, quad);
}

pub(crate) fn push_sprite(
    pending: &mut Vec<PendingDraw>,
    sprite: SpriteInstance,
    transform: Affine2D,
) {
    if let [.., PendingDraw::Sprites(glyphs), PendingDraw::SdfQuads(quads)] = pending.as_mut_slice()
    {
        if quads.len() <= MAX_LOOKBACK
            && glyphs.last().is_some_and(|s| s.ids[3] == sprite.ids[3])
            && quads
                .iter()
                .all(|quad| can_cross(quad, transform, std::slice::from_ref(&sprite)))
        {
            glyphs.push(sprite);
            return;
        }
    }
    if let Some(PendingDraw::Sprites(list)) = pending.last_mut() {
        if list.last().is_some_and(|s| s.ids[3] == sprite.ids[3]) {
            list.push(sprite);
            return;
        }
    }
    pending.push(PendingDraw::Sprites(vec![sprite]));
}

// Inverse-map the root viewport once per batch. Only cull simple axis-aligned
// draws. Two local units cover the shader fringe, two pixels cover rounding.
pub(crate) fn viewport(xf: Affine2D, size: (u32, u32)) -> Option<[f32; 4]> {
    let [sx, xy, yx, sy, tx, ty] = xf.0;
    if xy != 0.
        || yx != 0.
        || !(0.125..=16.).contains(&sx)
        || !(0.125..=16.).contains(&sy)
        || !bounded(tx)
        || !bounded(ty)
    {
        return None;
    }
    Some([
        (-tx - 2.) / sx - 2.,
        (-ty - 2.) / sy - 2.,
        (size.0 as f32 - tx + 2.) / sx + 2.,
        (size.1 as f32 - ty + 2.) / sy + 2.,
    ])
}

pub(crate) fn visible(rect: [f32; 4], viewport: [f32; 4], stroke: f32) -> bool {
    let [x, y, w, h] = rect;
    let [l, t, r, b] = viewport;
    let pad = 0.5 * stroke.abs();
    !valid(rect)
        || !bounded(pad)
        || (x + w + pad >= l && x - pad <= r && y + h + pad >= t && y - pad <= b)
}

fn can_cross(quad: &SdfQuadInstance, xf: Affine2D, sprites: &[SpriteInstance]) -> bool {
    // The last transform slot is also the overflow fallback. Its stored
    // matrix may differ from the requested one when the table is full.
    if sprites.len() > MAX_LOOKBACK
        || quad.ids[1..] != [0, 0, 0]
        || quad.ids[0] as usize >= crate::tables::MAX_TABLE_ROWS - 1
    {
        return false;
    }
    let [sx, xy, yx, sy, tx, ty] = xf.0;
    // Compare coordinates only in the same axis-aligned space. For very
    // large coordinates keep painter order rather than rely on f32 rounding.
    if xy != 0.0
        || yx != 0.0
        || !(0.25..=8.).contains(&sx)
        || !(0.25..=8.).contains(&sy)
        || !bounded(tx)
        || !bounded(ty)
    {
        return false;
    }
    let [x, y, w, h] = quad.bounds;
    let stroke = quad.stroke_params[0];
    if !valid(quad.bounds) || !bounded(stroke) || stroke < 0. {
        return false;
    }
    // sdf_quad.wgsl expands vertices by half the stroke plus two local
    // units. Add another device pixel for sample positions and rounding.
    let pad = stroke * 0.5 + 2.0 + sx.min(sy).recip();
    sprites.iter().all(|sprite| {
        let [u, v, a, b] = sprite.bounds;
        sprite.ids[0] == quad.ids[0]
            && sprite.ids[1] == 0
            && sprite.ids[3] == 0
            && valid(sprite.bounds)
            && (x + w + pad < u || u + a < x - pad || y + h + pad < v || v + b < y - pad)
    })
}

fn bounded(x: f32) -> bool {
    x.abs() <= 65_536.
}

fn valid(rect: [f32; 4]) -> bool {
    rect[2] > 0. && rect[3] > 0. && rect.into_iter().all(bounded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn rect(x: f32) -> SdfQuadInstance {
        SdfQuadInstance {
            bounds: [x, 0., 30., 28.],
            ..SdfQuadInstance::zeroed()
        }
    }
    fn glyph(x: f32) -> SpriteInstance {
        SpriteInstance {
            bounds: [x, 4., 8., 12.],
            ..SpriteInstance::zeroed()
        }
    }

    #[test]
    fn neighboring_labels_are_coalesced_but_their_order_is_preserved() {
        let mut pending = vec![
            PendingDraw::SdfQuads(vec![rect(0.)]),
            PendingDraw::Sprites(vec![glyph(6.)]),
        ];
        push_quad(&mut pending, rect(48.), Affine2D::IDENTITY);
        assert!(
            matches!(&pending[..],[PendingDraw::SdfQuads(q),PendingDraw::Sprites(s)] if q.len()==2 && q[1].bounds[0]==48. && s.len()==1)
        );
        push_quad(&mut pending, rect(2.), Affine2D::IDENTITY);
        assert!(matches!(
            &pending[..],
            [_, PendingDraw::Sprites(_), PendingDraw::SdfQuads(_)]
        ));
    }

    #[test]
    fn clipping_transform_stroke_and_range_are_barriers() {
        let q = rect(48.);
        let xf = Affine2D::IDENTITY;
        let s = glyph(8.);
        assert!(can_cross(&q, xf, &[s]));
        assert!(!can_cross(&q, xf, &[s, glyph(52.)]));
        assert!(!can_cross(&q, xf, &[glyph(38.)]));
        assert!(!can_cross(&q, xf, &[s; MAX_LOOKBACK + 1]));
        let mut overflow = q;
        let mut glyph_at_limit = s;
        overflow.ids[0] = crate::tables::MAX_TABLE_ROWS as u32 - 1;
        glyph_at_limit.ids[0] = overflow.ids[0];
        assert!(!can_cross(&overflow, xf, &[glyph_at_limit]));
        assert!(!can_cross(&q, Affine2D::rotation(0.5), &[s]));
        assert!(!can_cross(&q, xf, &[glyph(f32::NAN)]));
        assert!(!can_cross(&rect(f32::INFINITY), xf, &[s]));
        let mut wide = q;
        wide.stroke_params[0] = 24.;
        assert!(!can_cross(&wide, xf, &[glyph(28.)]));
        for id in [0, 1, 3] {
            let mut other = s;
            other.ids[id] = 1;
            assert!(!can_cross(&q, xf, &[other]));
        }
        let mut clipped = q;
        clipped.ids[2] = 1;
        assert!(!can_cross(&clipped, xf, &[s]));
    }

    #[test]
    fn a_scissor_must_break_a_batch_even_for_distant_cells() {
        let mut pending = vec![
            PendingDraw::SdfQuads(vec![rect(0.)]),
            PendingDraw::SetScissor(Some((0, 0, 50, 40))),
            PendingDraw::Sprites(vec![glyph(8.)]),
        ];
        push_quad(&mut pending, rect(100.), Affine2D::IDENTITY);
        assert!(matches!(
            &pending[..],
            [
                PendingDraw::SdfQuads(_),
                PendingDraw::SetScissor(_),
                PendingDraw::Sprites(_),
                PendingDraw::SdfQuads(_)
            ]
        ));
    }

    #[test]
    fn safe_merges_keep_the_same_per_cell_order_at_multiple_densities() {
        for scale in [0.5, 1.0, 1.25, 2.0] {
            let mut pending = Vec::new();
            for i in 0..100 {
                let x = (i % 10) as f32 * 80.;
                let y = (i / 10) as f32 * 54.;
                let mut cell = rect(x);
                cell.bounds = [x, y, 72., 44.];
                push_quad(&mut pending, cell, Affine2D::scale(scale, scale));
                let mut glyphs = [glyph(x + 20.), glyph(x + 30.), glyph(x + 40.)];
                for g in &mut glyphs {
                    g.bounds[1] += y;
                }
                if let Some(PendingDraw::Sprites(list)) = pending.last_mut() {
                    list.extend(glyphs);
                } else {
                    pending.push(PendingDraw::Sprites(glyphs.to_vec()));
                }
            }
            assert!(pending.len() < 20);
            let mut backgrounds = 0;
            let mut glyphs = 0;
            for cmd in pending {
                match cmd {
                    PendingDraw::SdfQuads(list) => backgrounds += list.len(),
                    PendingDraw::Sprites(list) => {
                        glyphs += list.len();
                        assert!(3 * backgrounds >= glyphs);
                    }
                    _ => unreachable!(),
                }
            }
            assert_eq!((backgrounds, glyphs), (100, 300));
        }
    }

    #[test]
    fn glyph_can_only_cross_disjoint_backgrounds() {
        let mut runs = vec![
            PendingDraw::Sprites(vec![glyph(5.)]),
            PendingDraw::SdfQuads(vec![rect(60.)]),
        ];
        push_sprite(&mut runs, glyph(24.), Affine2D::IDENTITY);
        assert_eq!(runs.len(), 2);
        push_sprite(&mut runs, glyph(57.), Affine2D::IDENTITY);
        assert_eq!(runs.len(), 3);
    }

    #[test]
    fn pan_zoom_ten_thousand_nodes_conservatively() {
        for scale in [0.5, 1., 2., 4.] {
            for offset in [0., 500., 1200.] {
                let view = viewport(
                    Affine2D([scale, 0., 0., scale, -offset, -offset]),
                    (800, 600),
                )
                .unwrap();
                let mut kept = 0;
                for i in 0..10000 {
                    let x = (i % 100) as f32 * 40.;
                    let y = (i / 100) as f32 * 40.;
                    if visible([x, y, 30., 30.], view, 6.) {
                        kept += 1;
                    } else {
                        let outside = |p: f32, extent: f32| {
                            (p + 35.) * scale - offset < 0. || (p - 5.) * scale - offset > extent
                        };
                        assert!(outside(x, 800.) || outside(y, 600.));
                    }
                }
                assert!(kept > 0 && kept < 1600);
            }
        }
        assert!(viewport(Affine2D::rotation(0.4), (800, 600)).is_none());
    }
}
