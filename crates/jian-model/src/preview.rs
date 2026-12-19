//! Deterministic previews are rendered by Jian itself. The camera fits the
//! deformed model, so very small assets need no manual scaling.
use image::ImageEncoder;
use jian_ui::{physics3d::*, prelude::*, scene3d::*, WgpuWindowHost};
use serde_json::{json, Value};

struct View(Scene3d);
impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        viewport_3d(self.0.clone()).bg(Color::rgb_u8(213, 236, 246))
    }
}

fn bounds(objects: &[Object3d]) -> (Vec3, Vec3) {
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = -low;
    for o in objects {
        for v in o.mesh.positions() {
            let p = o.transform.transform_point3((*v).into());
            low = low.min(p);
            high = high.max(p);
        }
    }
    (low, high)
}

pub fn inspect(model: &Model3d) -> Result<Value, String> {
    let objects = model.pose(1, Mat4::IDENTITY, None, 0., Playback3d::Once)?;
    let (min, max) = bounds(&objects);
    let triangles: usize = objects.iter().map(|o| o.mesh.indices().len() / 3).sum();
    let textured = objects
        .iter()
        .filter(|o| o.mesh.texture().is_some())
        .count();
    Ok(
        json!({"parts":model.part_names().collect::<Vec<_>>(),"nodes":model.node_names().collect::<Vec<_>>(),"primitives":objects.len(),
        "joints":model.joint_count(),"triangles":triangles,"textured_primitives":textured,
        "clips":model.clips().iter().map(|c|json!({"name":c.name,"seconds":c.duration})).collect::<Vec<_>>(),
        "min":min.to_array(),"max":max.to_array()}),
    )
}

pub fn render(
    model: &Model3d,
    yaw: f32,
    pitch: f32,
    clip: Option<&str>,
    time: f32,
) -> Result<Vec<u8>, String> {
    if !yaw.is_finite() || !pitch.is_finite() || pitch.abs() > 89. {
        return Err("invalid view angles".into());
    }
    let index = clip
        .map(|name| {
            model
                .clips()
                .iter()
                .position(|c| c.name == name)
                .ok_or("unknown clip")
        })
        .transpose()?;
    let mut objects = model.pose(1, Mat4::IDENTITY, index, time, Playback3d::Once)?;
    let (min, max) = bounds(&objects);
    let center = (max + min) * 0.5;
    let scale = (max - min).max_element();
    if !scale.is_finite() || scale <= 1e-8 {
        return Err("empty or degenerate model bounds".into());
    }
    for o in &mut objects {
        o.transform = Mat4::from_scale(Vec3::splat(1. / scale))
            * Mat4::from_translation(-center)
            * o.transform;
    }
    let (s, c) = yaw.to_radians().sin_cos();
    let (v, h) = pitch.to_radians().sin_cos();
    let dir = Vec3::new(h * s, v, h * c);
    let right = Vec3::new(c, 0., -s);
    let up = dir.cross(right);
    let mut distance = 0.5_f32;
    for o in &objects {
        for p in o.mesh.positions() {
            let p = o.transform.transform_point3((*p).into());
            let extent = p.dot(right).abs().max(p.dot(up).abs());
            distance = distance.max(p.dot(dir) + extent * 3.6);
        }
    }
    let scene = Scene3d {
        camera: Camera3d {
            eye: dir * distance,
            fov_y: 36_f32.to_radians(),
            ..Default::default()
        },
        objects,
        light_direction: dir - right * 0.55 + up * 0.74,
        ambient: 0.62,
        ..Default::default()
    };
    let mut host = WgpuWindowHost::new_offscreen(768, 768, 1.).map_err(|e| e.to_string())?;
    let view = host.new_entity(|_| View(scene));
    host.mount_root_view(&view);
    let (_, rgba) = host.render_offscreen_rgba8().map_err(|e| e.to_string())?;
    let mut png = vec![];
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, 768, 768, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

/// A repeatable drop test using the rest-pose bounding box as collider.
pub fn drop_test(model: &Model3d, impulse: [f32; 3]) -> Result<Value, String> {
    let objects = model.pose(1, Mat4::IDENTITY, None, 0., Playback3d::Once)?;
    let (low, high) = bounds(&objects);
    let h = ((high - low) * 0.5).max(Vec3::splat(0.005));
    if !h.is_finite()
        || h.max_element() > 1000.
        || !impulse.iter().all(|x| x.is_finite() && x.abs() <= 100.)
    {
        return Err("invalid physics dimensions or impulse".into());
    }
    let mut sim = Physics3d::default();
    let floor = sim.insert(
        RigidBodyBuilder::fixed().translation([0., -0.5, 0.].into()),
        ColliderBuilder::cuboid(1000., 0.5, 1000.),
    );
    let body = sim.insert(
        RigidBodyBuilder::dynamic()
            .translation([0., h.y + 2., 0.].into())
            .ccd_enabled(true),
        ColliderBuilder::cuboid(h.x, h.y, h.z)
            .restitution(0.4)
            .mass(1.),
    );
    sim.impulse(body, impulse.into());
    let mut first = None;
    let mut samples = vec![];
    for i in 1..=240 {
        sim.step();
        if sim.touching(body, floor) {
            first.get_or_insert(i);
        }
        if i % 30 == 0 {
            samples.push(sim.transform(body).unwrap().w_axis.truncate().to_array());
        }
    }
    Ok(
        json!({"collider":"box","half_extents":h.to_array(),"tick_hz":120,"first_contact_tick":first,
        "sample_interval":0.25,"centers":samples}),
    )
}
