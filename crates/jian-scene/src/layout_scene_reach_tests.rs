use super::*;
use crate::layout_scene::ScenePage;

fn rect(id: &str, x: f32, y: f32, w: f32, h: f32) -> SceneNode {
    let mut node = SceneNode::leaf(id, NodeKind::Rect);
    node.bounds = Rect::xywh(x, y, w, h);
    node
}

fn scene(roots: Vec<SceneNode>) -> LayoutScene {
    LayoutScene {
        pages: vec![ScenePage {
            id: "p".into(),
            name: String::new(),
            children: roots,
        }],
        active_page_index: 0,
    }
}

fn roots() -> Vec<SceneNode> {
    let mut plain = rect("plain", 0.0, 0.0, 50.0, 50.0);
    // Sticks out of its container and is turned about its own centre.
    let mut out = rect("out", 90.0, 10.0, 60.0, 4.0);
    out.rotation = 0.9;
    plain.children = vec![out];
    let mut turned = rect("turned", 200.0, 0.0, 80.0, 20.0);
    turned.rotation = 1.2;
    turned.flip_x = true;
    turned.children = vec![rect("inner", 270.0, -30.0, 30.0, 10.0)];
    let mut line = SceneNode::leaf("line", NodeKind::Line);
    line.bounds = Rect::xywh(20.0, 150.0, -60.0, -30.0);
    let mut path = SceneNode::leaf("path", NodeKind::Path);
    path.bounds = Rect::xywh(120.0, 100.0, 10.0, 10.0);
    path.points = [(120.0, 100.0), (160.0, 140.0), (100.0, 170.0)]
        .map(|(x, y)| Point2D::new(x, y))
        .to_vec();
    vec![plain, turned, line, path]
}

fn assert_same_hits(tracked: &LayoutScene, plain: &LayoutScene) {
    for zoom in [0.1, 1.0, 8.0] {
        for x in -30..80 {
            for y in -20..60 {
                let point = Point2D::new(x as f32 * 5.0, y as f32 * 5.0);
                assert_eq!(
                    tracked.node_path_at_doc_point(point, zoom),
                    plain.node_path_at_doc_point(point, zoom),
                    "{point:?} at {zoom}"
                );
            }
        }
    }
}

#[test]
fn tracking_never_changes_what_is_hit() {
    let plain = scene(roots());
    let mut tracked = scene(roots());
    tracked.track_hit_reach();
    assert_same_hits(&tracked, &plain);
}

#[test]
fn moving_nodes_moves_their_reach() {
    let (mut tracked, mut plain) = (scene(roots()), scene(roots()));
    tracked.track_hit_reach();
    assert_same_hits(&tracked, &plain);
    // A root of its own, and one inside another root.
    let moved = ["line".to_string(), "out".to_string()];
    assert!(tracked.translate_nodes(&moved, 45.0, 60.0));
    assert!(plain.translate_nodes(&moved, 45.0, 60.0));
    assert_same_hits(&tracked, &plain);
}

#[test]
fn a_root_is_passed_over_only_when_tracked_and_finite() {
    let far = Point2D::new(9000.0, 9000.0);
    let mut one = scene(vec![rect("a", 0.0, 0.0, 10.0, 10.0)]);
    assert!(!one.pages[0].children[0].is_out_of_reach(far, 1.0));
    one.track_hit_reach();
    assert!(one.pages[0].children[0].is_out_of_reach(far, 1.0));
    assert!(!one.pages[0].children[0].is_out_of_reach(far, 1e5));
    assert!(!one.clone().pages[0].children[0].is_out_of_reach(far, 1.0));

    let mut broken = scene(vec![rect("a", f32::NAN, 0.0, 10.0, f32::INFINITY)]);
    broken.track_hit_reach();
    assert!(!broken.pages[0].children[0].is_out_of_reach(far, 1.0));
}
