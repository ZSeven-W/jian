//! Platform-neutral painter contract for immediate-mode widgets.

use crate::geometry::{fold_alpha, Color, Point2D, Rect};
pub use crate::painter_types::{
    GlassMerge, GlassRefraction, ImageAdjustments, ImageBlendMode, ImageDrawMode,
    TextBaselineRequest, TextLayout, TextMetrics, VideoFrame, VideoFramePlacement,
};

/// Backend abstraction used by cross-platform widgets.
pub trait Painter {
    fn begin_frame(&mut self);
    fn end_frame(&mut self);

    /// Record an embedded 3D viewport. A non-3D host can decline the operation.
    fn draw_scene_3d(
        &mut self,
        _bounds: Rect,
        _scene: std::sync::Arc<crate::scene3d::Scene3d>,
    ) -> bool {
        false
    }

    fn fill_rect(&mut self, rect: Rect, color: Color);
    fn stroke_rect(&mut self, rect: Rect, color: Color, width: f32);
    /// Returns `true` when [`Painter::draw_text`] interprets `origin.y` as
    /// the alphabetic baseline (Skia `draw_str` / OpenPencil host convention)
    /// rather than the line-box top. Defaults to `false` (top-left).
    fn text_origin_is_baseline(&self) -> bool {
        false
    }
    /// Draws `layout` relative to the top-left `origin`; `origin.y` is not a
    /// font baseline unless [`Painter::text_origin_is_baseline`] returns `true`.
    /// Individual run origins are offsets from `origin`.
    fn draw_text(&mut self, layout: &TextLayout, origin: Point2D);
    fn clip_rect(&mut self, rect: Rect);

    fn clip_round_rect(&mut self, rect: Rect, radius: f32) {
        let _ = radius;
        self.clip_rect(rect);
    }

    fn clip_round_rect_per_corner(&mut self, rect: Rect, radii: [f32; 4]) {
        self.clip_round_rect(rect, radii[0]);
    }

    /// Intersect the current clip with an oval inscribed in `bounds`.
    /// Basic painters retain a bounded rounded-rect approximation; rich
    /// backends override this with their native oval/path clip.
    fn clip_oval(&mut self, bounds: Rect) {
        self.clip_round_rect(bounds, bounds.size.x.min(bounds.size.y) / 2.0);
    }

    /// Intersect the current clip with a closed polygon. Basic painters use
    /// its AABB so the API remains source-compatible; rendering hosts override
    /// this with an exact path clip.
    fn clip_polygon(&mut self, points: &[Point2D]) {
        if points.len() < 3 {
            self.clip_rect(Rect::ZERO);
            return;
        }
        let first = points[0];
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (first.x, first.y, first.x, first.y);
        for point in &points[1..] {
            min_x = min_x.min(point.x);
            min_y = min_y.min(point.y);
            max_x = max_x.max(point.x);
            max_y = max_y.max(point.y);
        }
        self.clip_rect(Rect::xywh(min_x, min_y, max_x - min_x, max_y - min_y));
    }

    /// Intersect the current clip with an SVG path fitted into `rect`.
    /// Rich backends honor `even_odd`; the compatibility fallback stays
    /// bounded to the destination rectangle.
    fn clip_svg_path_in_rect(&mut self, d: &str, rect: Rect, even_odd: bool) {
        let _ = (d, even_odd);
        self.clip_rect(rect);
    }

    fn stroke_line(&mut self, from: Point2D, to: Point2D, color: Color, width: f32);
    /// Stroke consecutive vertices of an open path in the supplied order.
    /// Backends may override this to emit a single joined native path.
    fn stroke_polyline(&mut self, points: &[Point2D], color: Color, width: f32) {
        for leg in points.windows(2) {
            self.stroke_line(leg[0], leg[1], color, width);
        }
    }
    fn fill_round_rect(&mut self, rect: Rect, radius: f32, color: Color);
    /// Paint a same-color run in order, under the current clip and transform.
    /// Radii are per rectangle. Painters without native batching retain the
    /// single-shape path, including alpha blending for overlaps.
    fn fill_round_rects(&mut self, items: &[(Rect, f32)], color: Color) {
        for &(rect, radius) in items {
            self.fill_round_rect(rect, radius, color);
        }
    }
    fn stroke_round_rect(&mut self, rect: Rect, radius: f32, color: Color, width: f32);
    fn fill_round_rect_per_corner(&mut self, rect: Rect, radii: [f32; 4], color: Color) {
        self.fill_round_rect(rect, radii[0], color);
    }
    fn stroke_round_rect_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        color: Color,
        width: f32,
    ) {
        self.stroke_round_rect(rect, radii[0], color, width);
    }
    fn stroke_svg_path(&mut self, d: &str, top_left: Point2D, size: f32, color: Color, width: f32);

    fn fill_svg_path(
        &mut self,
        _d: &str,
        _top_left: Point2D,
        _size: f32,
        _viewbox: f32,
        _color: Color,
    ) {
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_svg_path_with_fill_rule(
        &mut self,
        d: &str,
        top_left: Point2D,
        size: f32,
        viewbox: f32,
        color: Color,
        even_odd: bool,
    ) {
        let _ = even_odd;
        self.fill_svg_path(d, top_left, size, viewbox, color);
    }

    fn fill_svg_path_in_rect(&mut self, d: &str, rect: Rect, color: Color) {
        self.fill_svg_path(d, rect.origin, rect.size.x.max(rect.size.y), 1.0, color);
    }

    fn fill_svg_path_in_rect_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        color: Color,
        even_odd: bool,
    ) {
        let _ = even_odd;
        self.fill_svg_path_in_rect(d, rect, color);
    }

    fn stroke_svg_path_in_rect(&mut self, d: &str, rect: Rect, color: Color, width: f32) {
        self.stroke_svg_path(d, rect.origin, rect.size.x.max(rect.size.y), color, width);
    }

    fn fill_svg_path_in_rect_linear_gradient(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        _angle_deg: f32,
        opacity: f32,
    ) {
        if let Some((_, c)) = stops.first() {
            self.fill_svg_path_in_rect(d, rect, fold_alpha(*c, opacity));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_svg_path_in_rect_linear_gradient_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
        even_odd: bool,
    ) {
        let _ = even_odd;
        self.fill_svg_path_in_rect_linear_gradient(d, rect, stops, angle_deg, opacity);
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_inner_shadow_svg_path(
        &mut self,
        _d: &str,
        _rect: Rect,
        _offset_x: f32,
        _offset_y: f32,
        _blur: f32,
        _color: Color,
    ) {
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_inner_shadow_svg_path_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
        even_odd: bool,
    ) {
        let _ = even_odd;
        self.fill_inner_shadow_svg_path(d, rect, offset_x, offset_y, blur, color);
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_svg_path_in_rect_radial_gradient(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        _cx_frac: f32,
        _cy_frac: f32,
        _radius_frac: f32,
        opacity: f32,
    ) {
        if let Some((_, c)) = stops.first() {
            self.fill_svg_path_in_rect(d, rect, fold_alpha(*c, opacity));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_svg_path_in_rect_radial_gradient_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        cx_frac: f32,
        cy_frac: f32,
        radius_frac: f32,
        opacity: f32,
        even_odd: bool,
    ) {
        let _ = even_odd;
        self.fill_svg_path_in_rect_radial_gradient(
            d,
            rect,
            stops,
            cx_frac,
            cy_frac,
            radius_frac,
            opacity,
        );
    }

    fn fill_drop_shadow(&mut self, rect: Rect, radius: f32, blur: f32, color: Color) {
        let _ = blur;
        self.fill_round_rect(rect, radius, color);
    }

    /// Begin a Gaussian-blur layer: subsequent draws are captured into
    /// an offscreen layer that is blurred by `sigma` (px) when the
    /// matching [`Painter::restore`] pops it. `sigma <= 0` is a plain
    /// [`Painter::save`]. Backends without layer-filter support fall
    /// back to `save` (no blur) so callers stay balanced.
    fn push_blur_layer(&mut self, sigma: f32) {
        let _ = sigma;
        self.save();
    }

    /// Begin a bounded offscreen compositing layer. Draws until the matching
    /// [`Painter::restore`] are first combined in isolation, then land on the
    /// backdrop once with `opacity` and `mode`. Rich backends must create a
    /// real save-layer even for fully opaque source-over; that case still
    /// provides the isolation required by background blend stacks.
    fn push_composite_layer(&mut self, bounds: Rect, opacity: f32, mode: ImageBlendMode) {
        let _ = (bounds, opacity, mode);
        self.save();
    }

    /// Whether this backend can assemble a deferred mask source and composite
    /// it into an isolated destination with Porter-Duff `DstIn`.
    fn supports_pixel_masks(&self) -> bool {
        false
    }

    /// Begin the mask-source save-layer. On matching [`Painter::restore`],
    /// the assembled source is applied to the current isolated content using
    /// `DstIn`; luminance mode first converts source luminance into alpha.
    /// Callers must guard this with [`Painter::supports_pixel_masks`].
    fn push_mask_source_layer(&mut self, luminance: bool) {
        let _ = luminance;
        self.save();
    }

    /// Begin an isolated compositing layer. Draws until the matching
    /// [`Painter::restore`] are blended with the backdrop using `mode`.
    /// Backends without save-layer blend support degrade to source-over while
    /// preserving the caller's save/restore balance.
    fn push_blend_layer(&mut self, mode: ImageBlendMode) {
        let _ = mode;
        self.save();
    }

    /// Begin a save-layer initialized from a blurred copy of the
    /// already-painted backdrop. The caller owns the silhouette clip
    /// and balances this layer with [`Painter::restore`].
    fn push_backdrop_blur_layer(&mut self, sigma: f32) {
        let _ = sigma;
        self.save();
    }

    /// Like [`Painter::push_backdrop_blur_layer`], with the blurred backdrop
    /// also refracted through `glass`. Backends without refraction keep the
    /// plain frosted backdrop.
    fn push_glass_layer(&mut self, sigma: f32, glass: GlassRefraction) {
        let _ = glass;
        self.push_backdrop_blur_layer(sigma);
    }

    /// Whether this backend can retain offscreen layers across frames
    /// ([`Painter::begin_cached_layer`]). Callers paint directly otherwise.
    fn supports_cached_layers(&self) -> bool {
        false
    }

    /// Draw retained layer `key` into `dest` (the size it was recorded at).
    /// Returns `false`, drawing nothing, when the backend does not hold it.
    fn draw_cached_layer(&mut self, key: u64, dest: Rect) -> bool {
        let _ = (key, dest);
        false
    }

    /// Start recording retained layer `key` covering `bounds`, in the
    /// identity-transform coordinate space. Draws until the matching
    /// [`Painter::end_cached_layer`] land in the layer only; show it with
    /// [`Painter::draw_cached_layer`]. Returns `false` and records nothing
    /// when unsupported or when `bounds` is too large to retain.
    fn begin_cached_layer(&mut self, key: u64, bounds: Rect) -> bool {
        let _ = (key, bounds);
        false
    }

    /// Finish the layer a successful [`Painter::begin_cached_layer`] started.
    fn end_cached_layer(&mut self) {}

    fn fill_oval(&mut self, bounds: Rect, color: Color) {
        let radius = bounds.size.x.min(bounds.size.y) / 2.0;
        self.fill_round_rect(bounds, radius, color);
    }

    fn stroke_oval(&mut self, bounds: Rect, color: Color, width: f32) {
        let radius = bounds.size.x.min(bounds.size.y) / 2.0;
        self.stroke_round_rect(bounds, radius, color, width);
    }

    fn fill_dots(&mut self, centers: &[Point2D], radius: f32, color: Color) {
        for c in centers {
            self.fill_oval(
                Rect {
                    origin: Point2D::new(c.x - radius, c.y - radius),
                    size: Point2D::new(radius * 2.0, radius * 2.0),
                },
                color,
            );
        }
    }

    fn fill_polygon(&mut self, _points: &[Point2D], _color: Color) {}

    fn stroke_polygon(&mut self, points: &[Point2D], color: Color, width: f32) {
        if points.len() < 2 {
            return;
        }
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            self.stroke_line(a, b, color, width);
        }
    }

    /// True when drawing this image would not synchronously decode it
    /// AND the cached raster is at least `max_edge_px` on its longest
    /// edge. Backends that raster per required size answer `false` for a
    /// too-coarse cache hit so paint can request a sharper decode while
    /// still drawing what it already has. Backends without an
    /// asynchronous decode path keep the existing behavior by accepting
    /// encoded bytes as immediately drawable.
    fn image_decoded(&mut self, id: u64, encoded: &[u8], max_edge_px: u32) -> bool {
        let _ = (id, encoded, max_edge_px);
        true
    }

    /// True when SOME raster for this image is resident, even one too
    /// coarse for the current zoom. Paint draws it while a sharper
    /// decode is in flight; without this a zoom-in would drop a
    /// perfectly good image back to placeholder art.
    fn image_resident(&mut self, id: u64) -> bool {
        let _ = id;
        true
    }

    /// Draw a small blur-up placeholder raster for a full image that is still
    /// decoding. Platform backends may synchronously decode this bounded JPEG
    /// into a dedicated thumbnail cache; the full-image cache is untouched.
    fn draw_image_thumb(&mut self, rect: Rect, image_id: u64, jpeg: &[u8]) {
        let _ = (rect, image_id, jpeg);
    }

    fn draw_image(&mut self, _rect: Rect, _image_id: u64, _encoded: &[u8]) {}

    fn draw_image_with_mode(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
    ) {
        let _ = mode;
        self.draw_image(rect, image_id, encoded);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_image_with_options(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
    ) {
        let _ = (adjustments, opacity, corner_radius);
        self.draw_image_with_mode(rect, image_id, encoded, mode);
    }

    /// Draw an image with an optional Figma affine fill transform.
    ///
    /// `transform` maps the destination node's normalized unit square into
    /// normalized image UV coordinates. Backends that have not implemented
    /// affine image sampling retain the existing placement-mode behaviour.
    #[allow(clippy::too_many_arguments)]
    fn draw_image_with_options_and_transform(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
        transform: Option<[f32; 6]>,
    ) {
        let _ = transform;
        self.draw_image_with_options(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
        );
    }

    /// Draw an image with affine sampling and an explicit compositing mode.
    ///
    /// The default deliberately routes through the pre-existing transform
    /// method so third-party painters remain source-compatible and render new
    /// documents as `Normal` until they opt into blend support.
    #[allow(clippy::too_many_arguments)]
    fn draw_image_with_options_transform_and_blend(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
        transform: Option<[f32; 6]>,
        blend_mode: ImageBlendMode,
    ) {
        let _ = blend_mode;
        self.draw_image_with_options_and_transform(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
            transform,
        );
    }

    /// Draw an image with a dedicated TILE scale. The additive entry point
    /// keeps existing painter implementations source-compatible; backends
    /// that do not opt in retain the historical neutral scale.
    #[allow(clippy::too_many_arguments)]
    fn draw_image_with_options_transform_blend_and_tile_scale(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
        transform: Option<[f32; 6]>,
        blend_mode: ImageBlendMode,
        original_size: Option<[f32; 2]>,
        tile_scale: f32,
    ) {
        let _ = (original_size, tile_scale);
        self.draw_image_with_options_transform_and_blend(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
            transform,
            blend_mode,
        );
    }

    /// Draw one decoded video picture. `slot` names the place it plays in, so
    /// a backend can overwrite the previous picture there instead of keeping
    /// both. Returns `false` when the backend cannot draw raw pixels and the
    /// caller should show the poster instead.
    fn draw_video_frame(
        &mut self,
        _slot: u64,
        _frame: &VideoFrame,
        _placement: VideoFramePlacement,
    ) -> bool {
        false
    }

    fn fill_round_rect_linear_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        stops: &[(f32, Color)],
        _angle_deg: f32,
        opacity: f32,
    ) {
        if let Some((_, c)) = stops.first() {
            self.fill_round_rect(rect, radius, fold_alpha(*c, opacity));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round_rect_linear_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        stops: &[(f32, Color)],
        _angle_deg: f32,
        opacity: f32,
    ) {
        if let Some((_, c)) = stops.first() {
            self.fill_round_rect_per_corner(rect, radii, fold_alpha(*c, opacity));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round_rect_radial_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        stops: &[(f32, Color)],
        _cx_frac: f32,
        _cy_frac: f32,
        _radius_frac: f32,
        opacity: f32,
    ) {
        if let Some((_, c)) = stops.first() {
            self.fill_round_rect(rect, radius, fold_alpha(*c, opacity));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round_rect_radial_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        stops: &[(f32, Color)],
        _cx_frac: f32,
        _cy_frac: f32,
        _radius_frac: f32,
        opacity: f32,
    ) {
        if let Some((_, c)) = stops.first() {
            self.fill_round_rect_per_corner(rect, radii, fold_alpha(*c, opacity));
        }
    }

    /// Paint a uniform-grid mesh gradient. `colors` is a row-major
    /// `rows`×`cols` lattice. The default impl falls back to the
    /// first-vertex colour as a flat fill — backends that can Gouraud-
    /// interpolate (the native Skia host) override this. Keeping the
    /// solid fallback here lets the capture / CanvasKit / frame backends
    /// compile and render *something* without per-vertex support.
    fn fill_round_rect_mesh_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        _rows: u32,
        _cols: u32,
        colors: &[Color],
        opacity: f32,
    ) {
        if let Some(c) = colors.first() {
            self.fill_round_rect(rect, radius, fold_alpha(*c, opacity));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round_rect_mesh_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        _rows: u32,
        _cols: u32,
        colors: &[Color],
        opacity: f32,
    ) {
        if let Some(c) = colors.first() {
            self.fill_round_rect_per_corner(rect, radii, fold_alpha(*c, opacity));
        }
    }

    /// Paint a native SkSL shader fill. `sksl` is the RAW (untrusted)
    /// source (entrypoint `half4 main(float2 fragCoord)`); `uniforms`
    /// carries `(name, values)` bindings (length 1 = float, 2/3/4 =
    /// vec*); `fallback` is the visible solid colour to paint when the
    /// backend can't compile / run the program. The default impl is the
    /// solid fallback — only the native Skia host overrides this with a
    /// real cached `RuntimeEffect`. Web / capture / frame backends keep
    /// this fallback (documented parity gap, same as mesh gradients).
    fn fill_round_rect_shader(
        &mut self,
        rect: Rect,
        radius: f32,
        _sksl: &str,
        _uniforms: &[(&str, &[f32])],
        opacity: f32,
        fallback: Color,
    ) {
        self.fill_round_rect(rect, radius, fold_alpha(fallback, opacity));
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_round_rect_shader_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        _sksl: &str,
        _uniforms: &[(&str, &[f32])],
        opacity: f32,
        fallback: Color,
    ) {
        self.fill_round_rect_per_corner(rect, radii, fold_alpha(fallback, opacity));
    }

    fn save(&mut self);
    fn restore(&mut self);
    fn translate(&mut self, offset: Point2D);
    fn scale(&mut self, _scale: Point2D, _pivot: Point2D) {}
    fn rotate(&mut self, _radians: f32, _pivot: Point2D) {}

    fn resize(&mut self, width: u32, height: u32);
    fn dpi_scale(&self) -> f32;

    fn measure_text(&mut self, text: &str, font_size: f32) -> f32 {
        self.measure_text_weighted(text, font_size, 400)
    }

    fn measure_text_weighted(&mut self, text: &str, font_size: f32, _weight: u16) -> f32 {
        let mut w = 0.0;
        for c in text.chars() {
            w += if c.is_ascii() {
                font_size * 0.55
            } else {
                font_size
            };
        }
        w
    }

    /// Distance from a text run's top edge to its alphabetic baseline.
    /// Backends without font metrics preserve the historical approximation.
    fn text_ascent(&mut self, font_size: f32, _weight: u16) -> f32 {
        font_size * 0.8
    }

    /// Family-aware ascent for canvas text. The default keeps compatibility
    /// with backends that only implement [`Painter::text_ascent`].
    fn text_ascent_family(&mut self, font_size: f32, _family: &str, weight: u16) -> f32 {
        self.text_ascent(font_size, weight)
    }

    /// Distance from the top of the first line box to its alphabetic baseline.
    /// Rich backends shape `request.text` with the requested family/style and
    /// authored line height. The default deliberately preserves the historical
    /// ascent-only behavior for capture/estimate backends.
    fn text_first_baseline(&mut self, request: &TextBaselineRequest<'_>) -> f32 {
        let _ = (request.text, request.italic, request.line_height);
        self.text_ascent_family(request.font_size, request.font_family, request.font_weight)
    }

    fn measure_text_styled(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        italic: bool,
    ) -> f32 {
        let _ = italic;
        self.measure_text_weighted(text, font_size, weight)
    }

    /// Measure text width using a specific font `family`, so an editable
    /// field's caret / selection geometry lines up with the glyphs it
    /// actually paints. The family-blind [`Painter::measure_text`]
    /// resolves the backend's default font, which on native differs from
    /// a named draw family like "Inter" (named families go through the
    /// system `FontMgr`, the default uses bundled Roboto) — that gap is
    /// what makes a hand-positioned caret drift. The default impl
    /// forwards to `measure_text`; backends that resolve named families
    /// (native skia) override this to measure with `family`.
    fn measure_text_family(&mut self, text: &str, font_size: f32, _family: &str) -> f32 {
        self.measure_text(text, font_size)
    }

    fn measure_text_family_styled(
        &mut self,
        text: &str,
        font_size: f32,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> f32 {
        let _ = family;
        self.measure_text_styled(text, font_size, weight, italic)
    }

    /// Measure the paragraph line box and visible glyph bounds for one styled
    /// line. Backends with real shaping should override this; the default keeps
    /// the legacy `font_size` line box so capture and lightweight painters
    /// remain deterministic.
    fn measure_text_metrics_family_styled(
        &mut self,
        text: &str,
        font_size: f32,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> TextMetrics {
        let width = self.measure_text_family_styled(text, font_size, family, weight, italic);
        TextMetrics::line_box(width, font_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{CapturePainter, PaintOp};

    #[test]
    fn fill_svg_path_in_rect_forwards_destination_extent_to_scalar_fallback() {
        let mut p = CapturePainter::default();
        let rect = Rect::xywh(2.0, 3.0, 12.0, 18.0);

        p.fill_svg_path_in_rect("M0 0h1v1z", rect, Color::RED);

        assert!(matches!(
            p.ops.as_slice(),
            [PaintOp::FillSvgPath {
                top_left,
                size,
                viewbox,
                color,
                ..
            }] if *top_left == rect.origin
                && *size == rect.size.y
                && *viewbox == 1.0
                && *color == Color::RED
        ));
    }

    #[test]
    fn fill_rule_variant_defaults_to_existing_path_fill() {
        let mut p = CapturePainter::default();
        let rect = Rect::xywh(2.0, 3.0, 12.0, 18.0);

        p.fill_svg_path_in_rect_with_fill_rule("M0 0h1v1z", rect, Color::RED, true);

        assert!(matches!(p.ops.as_slice(), [PaintOp::FillSvgPath { .. }]));
    }

    #[test]
    fn image_thumb_hook_defaults_to_a_no_op() {
        let mut p = CapturePainter::default();

        p.draw_image_thumb(Rect::xywh(0.0, 0.0, 20.0, 10.0), 7, b"jpeg");

        assert!(p.ops.is_empty());
    }
}

#[cfg(test)]
mod polyline_tests {
    use super::*;
    use crate::test_support::{CapturePainter, PaintOp};
    #[test]
    fn fallback_strokes_both_legs_without_a_closing_chord() {
        let mut p = CapturePainter::default();
        let points = [Point2D::ZERO, Point2D::X, Point2D::ONE];
        let ink = Color::rgb_u8(10, 20, 30);
        p.stroke_polyline(&[], ink, 2.0);
        p.stroke_polyline(&points[..1], ink, 2.0);
        p.stroke_polyline(&points, ink, 2.0);
        assert_eq!(p.ops.len(), 2);
        for (op, pair) in p.ops.iter().zip(points.windows(2)) {
            assert!(
                matches!(op,PaintOp::StrokeLine(a,b,c,w) if *a==pair[0]&&*b==pair[1]&&*c==ink&&*w==2.0)
            );
        }
    }
}
