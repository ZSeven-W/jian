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
