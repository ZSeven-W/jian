#![cfg(not(target_arch = "wasm32"))]
use jian_ui::{prelude::*, scene3d::*, WgpuWindowHost};

fn scene(color: Color) -> Scene3d {
    Scene3d {
        ambient: 1.,
        objects: vec![
            Object3d::cuboid(42, Vec3::Z, Vec3::ONE, color),
            // Draw the rear object last. Only depth testing keeps the first one visible.
            Object3d::cuboid(7, Vec3::ZERO, Vec3::splat(2.), Color::BLUE),
        ],
        ..Default::default()
    }
}

#[derive(Default)]
struct Probe(Vec<u64>);
impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let overlay = entity.clone();
        div()
            .size_full()
            .bg(Color::BLACK)
            .child(
                viewport_3d(scene(Color::RED))
                    .absolute()
                    .left(10.)
                    .top(10.)
                    .size(100.)
                    .on_pick(move |hit, _, app| entity.update(app, |v, _| v.0.push(hit.id))),
            )
            .child(
                viewport_3d(scene(Color::GREEN))
                    .absolute()
                    .left(120.)
                    .top(10.)
                    .size(100.),
            )
            .child(
                div()
                    .absolute()
                    .left(57.)
                    .top(57.)
                    .size(6.)
                    .bg(Color::WHITE)
                    .on_click(move |_, _, app| overlay.update(app, |v, _| v.0.push(0))),
            )
    }
}

#[test]
fn depth_two_viewports_overlay_and_picking_survive_resize_and_device_loss() {
    let mut host = WgpuWindowHost::new_offscreen(460, 240, 2.).unwrap();
    let root = host.new_entity(|_| Probe::default());
    host.mount_root_view(&root);
    for scale in [2, 1, 1] {
        let width = 230 * scale;
        let (_, rgba) = host.render_offscreen_rgba8().unwrap();
        let pixel = |x: u32, y: u32| {
            let offset = ((y * scale * width + x * scale) * 4) as usize;
            &rgba[offset..offset + 4]
        };
        assert_eq!(pixel(60, 60), [255; 4]);
        assert_eq!(pixel(51, 60), [255, 0, 0, 255]);
        assert_eq!(pixel(35, 60), [0, 0, 255, 255]);
        assert_eq!(pixel(170, 60), [0, 255, 0, 255]);
        assert_eq!(pixel(13, 13), [0, 0, 0, 255]);
        assert!(host.click(Point2D::new(60., 60.)));
        assert!(host.click(Point2D::new(51., 60.)));
        assert!(host.click(Point2D::new(35., 60.)));
        if scale == 2 {
            host.resize(230, 120, 1.).unwrap();
        } else {
            host.mark_device_lost("test");
        }
    }
    assert_eq!(
        host.read_entity(&root, |p| p.0.clone()),
        [0, 42, 7, 0, 42, 7, 0, 42, 7]
    );
}

struct Clipped(bool);
impl Render for Clipped {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut world = Scene3d::default();
        if self.0 {
            world.ambient = 1.;
            world.objects.push(Object3d::cuboid(
                1,
                Vec3::ZERO,
                Vec3::new(8., 8., 1.),
                Color::GREEN,
            ));
        }
        div()
            .size_full()
            .bg(Color::RED)
            .child(viewport_3d(world).size(100.).rounded(35.).overflow_hidden())
    }
}

#[test]
fn rounded_clip_and_empty_frame_do_not_leak_pixels() {
    let mut host = WgpuWindowHost::new_offscreen(100, 100, 1.).unwrap();
    let root = host.new_entity(|_| Clipped(true));
    host.mount_root_view(&root);
    for visible in [true, false, true] {
        host.update_entity(&root, |v, cx| {
            v.0 = visible;
            cx.notify();
        });
        let (_, pixels) = host.render_offscreen_rgba8().unwrap();
        assert_eq!(&pixels[0..4], [255, 0, 0, 255]);
        let center = 4 * (50 * 100 + 50);
        let expected = if visible {
            [0, 255, 0, 255]
        } else {
            [255, 0, 0, 255]
        };
        assert_eq!(&pixels[center..center + 4], expected);
    }
}

struct MapProbe;
impl Render for MapProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let front = Mesh3d::new(
            vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
            vec![0, 1, 2, 0, 2, 3],
        )
        .unwrap()
        .with_uvs(vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]])
        .unwrap();
        let mut tex = Texture3d::from_rgba8(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 0,
            ],
        )
        .unwrap();
        tex.nearest = true;
        tex.cutoff = 0.5;
        let mut world = Scene3d {
            ambient: 1.,
            ..Default::default()
        };
        world.objects.push(Object3d::new(
            2,
            front.clone().with_texture(tex).unwrap(),
            Mat4::IDENTITY,
            Color::WHITE,
        ));
        world.objects.push(Object3d::new(
            3,
            front,
            Mat4::from_translation(Vec3::NEG_Z),
            Color::rgb_u8(255, 255, 0),
        ));
        let b = Rect::xywh(0., 0., 128., 128.);
        assert_eq!(world.pick(b, Point2D::new(50., 50.)).unwrap().id, 2);
        assert_eq!(world.pick(b, Point2D::new(78., 78.)).unwrap().id, 3);
        viewport_3d(world)
    }
}

#[test]
fn uv_orientation_and_alpha_cutout_match_ray_picking() {
    let mut host = WgpuWindowHost::new_offscreen(128, 128, 1.).unwrap();
    let root = host.new_entity(|_| MapProbe);
    host.mount_root_view(&root);
    let (_, pixels) = host.render_offscreen_rgba8().unwrap();
    for (x, y, c) in [
        (50, 50, [255, 0, 0]),
        (78, 50, [0, 255, 0]),
        (50, 78, [0, 0, 255]),
        (78, 78, [255, 255, 0]),
    ] {
        let i = (y * 128 + x) * 4;
        assert_eq!(&pixels[i..i + 3], c);
    }
}

struct LightProbe(bool);
impl Render for LightProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        viewport_3d(Scene3d {
            camera: Camera3d {
                eye: Vec3::new(0., 4., 6.),
                ..Default::default()
            },
            light_direction: Vec3::new(-1., 1., 0.3),
            shadow: self.0.then_some((Vec3::ZERO, 5.)),
            objects: vec![
                Object3d::cuboid(
                    1,
                    Vec3::new(0., -0.1, 0.),
                    Vec3::new(10., 0.2, 8.),
                    Color::WHITE,
                ),
                Object3d::cuboid(2, Vec3::Y * 0.85, Vec3::new(0.8, 1.7, 0.8), Color::RED),
            ],
            ..Default::default()
        })
    }
}

#[test]
fn directional_shadow_darkens_receiver_and_can_be_disabled() {
    let mut host = WgpuWindowHost::new_offscreen(240, 180, 1.).unwrap();
    let view = host.new_entity(|_| LightProbe(false));
    host.mount_root_view(&view);
    let (_, lit) = host.render_offscreen_rgba8().unwrap();
    host.update_entity(&view, |v, cx| {
        v.0 = true;
        cx.notify()
    });
    let (_, shadow) = host.render_offscreen_rgba8().unwrap();
    let darker = lit
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shadow.as_chunks::<4>().0)
        .filter(|(l, s)| l[0] > 180 && l[1] > 180 && l[0].saturating_sub(s[0]) > 35)
        .count();
    assert!(darker > 100, "shadow covers {darker} pixels");
    host.update_entity(&view, |v, cx| {
        v.0 = false;
        cx.notify()
    });
    let (_, again) = host.render_offscreen_rgba8().unwrap();
    assert_eq!(lit, again);
}

#[test]
fn layered_reflection_changes_the_same_mesh_in_both_light_modes() {
    struct Surface(Reflectance3d, bool);
    impl Render for Surface {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mesh = Mesh3d::cube()
                .with_finish(Finish3d {
                    opacity: 1.,
                    metallic: 0.,
                    roughness: 0.32,
                    emission: 0.,
                    normal_scale: 0.,
                    normal_map: None,
                })
                .unwrap()
                .with_reflectance(self.0)
                .unwrap();
            let mut s = Scene3d {
                softbox: self.1,
                light_direction: Vec3::new(0.36, 0.38, 1.),
                ..Default::default()
            };
            s.objects.push(Object3d::new(
                1,
                mesh,
                Mat4::from_rotation_y(0.31),
                Color::rgb_u8(113, 65, 84),
            ));
            viewport_3d(s).size(128.)
        }
    }
    assert!(Mesh3d::cube()
        .with_reflectance(Reflectance3d {
            sheen: f32::NAN,
            ..Default::default()
        })
        .is_err());
    let mut host = WgpuWindowHost::new_offscreen(128, 128, 1.).unwrap();
    let root = host.new_entity(|_| Surface(Default::default(), false));
    host.mount_root_view(&root);
    for soft in [false, true] {
        let mut paint = |props| {
            host.update_entity(&root, |v, cx| {
                *v = Surface(props, soft);
                cx.notify()
            });
            host.render_offscreen_rgba8().unwrap().1
        };
        let base = paint(Reflectance3d::default());
        for r in [
            Reflectance3d {
                specular: 0.,
                ..Default::default()
            },
            Reflectance3d {
                clearcoat: 1.,
                ..Default::default()
            },
            Reflectance3d {
                sheen: 0.9,
                ..Default::default()
            },
            Reflectance3d {
                anisotropy: 0.94,
                ..Default::default()
            },
        ] {
            let changed = paint(r);
            assert!(
                base.iter().zip(&changed).filter(|(a, b)| a != b).count() > 16,
                "{soft} {r:?}"
            );
        }
    }
}

#[test]
fn vertex_colors_tint_the_object_and_strands_keep_the_light_of_their_root() {
    struct Painted(Color, [u8; 4], [f32; 3]);
    impl Render for Painted {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let sheet = Mesh3d::new(
                vec![[-2., -2., 0.], [2., -2., 0.], [2., 2., 0.], [-2., 2., 0.]],
                vec![0, 1, 2, 0, 2, 3],
            )
            .unwrap()
            .with_normals(vec![self.2; 4])
            .unwrap()
            .with_colors(vec![self.1; 4])
            .unwrap();
            viewport_3d(Scene3d {
                light_direction: Vec3::Y,
                ambient: if self.2 == [0., 0., 1.] { 1. } else { 0.2 },
                objects: vec![Object3d::new(1, sheet, Mat4::IDENTITY, self.0)],
                ..Default::default()
            })
            .size(64.)
        }
    }
    let mut host = WgpuWindowHost::new_offscreen(64, 64, 1.).unwrap();
    let root = host.new_entity(|_| Painted(Color::WHITE, [0; 4], [0., 0., 1.]));
    host.mount_root_view(&root);
    let mut center = |color, tint, normal| {
        host.update_entity(&root, |v, cx| {
            *v = Painted(color, tint, normal);
            cx.notify()
        });
        let (_, rgba) = host.render_offscreen_rgba8().unwrap();
        let i = (32 * 64 + 32) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let front = [0., 0., 1.];
    assert_eq!(center(Color::WHITE, [200, 30, 10, 0], front), [200, 30, 10]);
    assert_eq!(center(Color::RED, [200, 30, 10, 0], front), [200, 0, 0]);
    // This normal leans away from the camera and up to the light. A sheet
    // shows its unlit back; a strand stays lit from above.
    let away = [0., 0.8, -0.6];
    let sheet = center(Color::WHITE, [255, 255, 255, 0], away);
    let strand = center(Color::WHITE, [255; 4], away);
    assert!(strand[0] > sheet[0] + 40, "{sheet:?} {strand:?}");
}

#[test]
fn glossy_strands_keep_their_color_at_normal_incidence() {
    struct Swatch;
    impl Render for Swatch {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mesh = Mesh3d::new(
                vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                vec![0, 1, 2, 0, 2, 3],
            )
            .unwrap()
            .with_normals(vec![[0., 0., 1.]; 4])
            .unwrap()
            .with_colors(vec![[200, 124, 100, 255]; 4])
            .unwrap()
            .with_finish(Finish3d {
                opacity: 1.,
                metallic: 0.,
                roughness: 0.23,
                emission: 0.,
                normal_scale: 0.,
                normal_map: None,
            })
            .unwrap();
            viewport_3d(Scene3d {
                camera: Camera3d {
                    fov_y: 8.3_f32.to_radians(),
                    ..Default::default()
                },
                objects: vec![Object3d::new(1, mesh, Mat4::IDENTITY, Color::WHITE)],
                softbox: true,
                ambient: 0.52,
                light_direction: Vec3::new(-0.4, 0.5, 1.),
                ..Default::default()
            })
            .size(128.)
        }
    }
    // The strand normal follows the view across this entire swatch.
    // Check the whole interior since round-off varies from pixel to pixel.
    let mut host = WgpuWindowHost::new_offscreen(128, 128, 1.).unwrap();
    let root = host.new_entity(|_| Swatch);
    host.mount_root_view(&root);
    let (_, pixels) = host.render_offscreen_rgba8().unwrap();
    let (pixels, trailing) = pixels.as_chunks::<4>();
    assert!(trailing.is_empty());
    assert_eq!(pixels.len(), 128 * 128);
    let dark = pixels
        .iter()
        .enumerate()
        .filter(|(i, rgba)| {
            (8..120).contains(&(i % 128)) && (8..120).contains(&(i / 128)) && rgba[0] < 90
        })
        .count();
    assert_eq!(dark, 0, "unexpected dark pixels on the lit swatch");
}

#[test]
fn direct_capture_keeps_the_requested_extent_with_strand_weights() {
    let (w, h) = (129, 97);
    let mut host = WgpuWindowHost::new_offscreen(w, h, 1.).unwrap();
    let mut view = scene(Color::RED);
    let base = view.objects[0].mesh.clone();
    let mut tint = vec![[255, 255, 255, 0]; base.positions().len()];
    tint[0][3] = 1;
    let coated = base.clone().with_colors(tint).unwrap();
    // Switch sampling conditions on the same readback target, including
    // the row-padding path. Even one weighted vertex opts into strands.
    for mesh in [base.clone(), coated, base] {
        view.objects[0].mesh = mesh;
        let pixels = host.render_viewport_rgba8(&view).unwrap();
        assert_eq!(pixels.len(), (w * h * 4) as usize);
        let center = (((h / 2) * w + w / 2) * 4) as usize;
        assert!(pixels[center] > pixels[center + 2]);
    }
}
