use jian_model::Recipe;
use jian_ui::scene3d::*;
use serde_json::json;

#[test]
fn glb_round_trip_keeps_pose_uv_skin_and_clip_names() {
    let recipe = Recipe::parse(include_bytes!("../examples/rabbit.json")).unwrap();
    let bytes = recipe.compile().unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let model = Model3d::from_bytes(&bytes).unwrap();
    assert_eq!(model.primitive_count(), 32);
    assert_eq!(model.joint_count(), 33);
    assert_eq!(model.clips()[0].name, "wave");
    assert_eq!(model.clips()[1].name, "hop");
    let arm = model.part_names().position(|n| n == "right_arm").unwrap();
    let pose = |time, mode| model.pose(20, Mat4::IDENTITY, Some(0), time, mode).unwrap();
    let a = pose(0., Playback3d::Once);
    let b = pose(0.5, Playback3d::Once);
    assert_eq!(a[arm].id, 20 + arm as u64);
    assert!(a[0].mesh.texture().is_some());
    assert_eq!(a[0].mesh.uvs(), b[0].mesh.uvs());
    assert_ne!(a[arm].mesh.positions(), b[arm].mesh.positions());
    assert_eq!(b[arm], pose(2.5, Playback3d::Loop)[arm]);
    assert_eq!(
        pose(5., Playback3d::Once)[arm],
        pose(2., Playback3d::Once)[arm]
    );
    assert!(model
        .pose(0, Mat4::IDENTITY, Some(2), 0., Playback3d::Loop)
        .is_err());
}

#[test]
fn weighted_child_and_inverse_bind_match_expected_vertices() {
    let recipe = Recipe::parse(
        &serde_json::to_vec(&json!({
            "name":"joint test",
            "parts":[{"id":"handle","kind":"group","at":[1,0,0]},
                     {"id":"tip","kind":"mesh","parent":"handle","at":[1,0,0],"blend_parent":1,
                        "vertices":[[0,-0.5,0],[1,0,0],[0,0.5,0]],"indices":[0,1,2]}],
            "clips":[{"name":"extend","tracks":[{"part":"tip","channel":"translate",
                "keys":[[0,1,0,0],[1,3,0,0]]}]}]
        }))
        .unwrap(),
    )
    .unwrap();
    let m = Model3d::from_bytes(&recipe.compile().unwrap()).unwrap();
    let p = m
        .pose(
            0,
            Mat4::from_translation(Vec3::Y),
            Some(0),
            0.5,
            Playback3d::Once,
        )
        .unwrap();
    assert_eq!(
        p[0].mesh.positions(),
        &[[2., -0.5, 0.], [3.5, 0., 0.], [3., 0.5, 0.]]
    );
    assert_eq!(p[0].transform, Mat4::from_translation(Vec3::Y));
}

#[test]
fn malformed_edits_and_truncated_assets_return_errors() {
    for parts in [
        json!([{"id":"a"},{"id":"a"}]),
        json!([{"id":"ear","parent":"nowhere"}]),
        json!([{"id":"a","parent":"b"},{"id":"b","parent":"a"}]),
        json!([{"id":"hat","color":"purple"}]),
        json!([{"id":"x","kind":"lathe","profile":[[1,0]]}]),
        json!([{"id":"foo","kind":"mesh","vertices":[[0,0,0]],"indices":[0,2,1]}]),
    ] {
        let recipe: Recipe = serde_json::from_value(json!({"name":"bad","parts":parts})).unwrap();
        assert!(recipe.compile().is_err());
    }
    assert!(Model3d::from_bytes(b"glTF").is_err());
}

#[test]
fn external_gltf_resolver_and_nonindexed_triangles() {
    let document = json!({
        "asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"translation":[3,0,0]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "buffers":[{"uri":"triangle.bin","byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
    });
    let data = serde_json::to_vec(&document).unwrap();
    assert!(Model3d::from_bytes(&data).is_err());
    let model = Model3d::from_bytes_with(&data, |uri| {
        assert_eq!(uri, "triangle.bin");
        Ok([0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect())
    })
    .unwrap();
    let objects = model
        .pose(0, Mat4::IDENTITY, None, 0., Playback3d::Once)
        .unwrap();
    assert_eq!(objects[0].mesh.indices(), &[0, 1, 2]);
    assert_eq!(objects[0].transform.w_axis.x, 3.);
}
