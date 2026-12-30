#![cfg(feature = "model-3d")]
use base64::{engine::general_purpose::STANDARD, Engine};
use jian_ui::scene3d::{Mat4, Model3d, Playback3d};
use serde_json::json;
#[test]
fn gltf_vertex_tint_is_encoded_once_and_does_not_enable_strands() {
    let mut bytes = vec![];
    for v in [0f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        bytes.extend_from_slice(&v.to_le_bytes())
    }
    bytes.extend_from_slice(&[255, 0, 0, 255, 0, 128, 0, 255, 0, 0, 255, 255]);
    let document = json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"COLOR_0":1}}]}],
        "buffers":[{"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}",STANDARD.encode(bytes))}],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
        {"bufferView":1,"normalized":true,"componentType":5121,"count":3,"type":"VEC4"}]
    });
    let asset = Model3d::from_bytes(&serde_json::to_vec(&document).unwrap()).unwrap();
    let parts = asset
        .pose(0, Mat4::IDENTITY, None, 0., Playback3d::Once)
        .unwrap();
    assert_eq!(
        parts[0].mesh.colors().unwrap(),
        &[[255, 0, 0, 0], [0, 188, 0, 0], [0, 0, 255, 0]]
    );
    assert!(!parts[0].mesh.has_strands());
    let mut malformed = document;
    malformed["accessors"][1]["count"] = json!(2);
    assert!(Model3d::from_bytes(&serde_json::to_vec(&malformed).unwrap()).is_err());
}
