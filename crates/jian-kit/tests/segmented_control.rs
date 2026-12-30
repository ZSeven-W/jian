use jian_kit::{Density, SegmentItem, SegmentedControl, Theme};
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{Modifiers, TestAppContext};

#[derive(Default)]
struct Choices {
    selected: [usize; 2],
    focus: [FocusHandle; 2],
    disabled: bool,
    changes: usize,
}
impl Render for Choices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = v_flex().size_full().items_center().gap(12.);
        for (group, id) in ["design", "output"].into_iter().enumerate() {
            let entity = cx.entity();
            let items = vec![
                SegmentItem::new("auto", "Otomatis"),
                SegmentItem::new("2D", "2D"),
                SegmentItem::new("3D", "3D"),
            ];
            panel = panel.child(
                SegmentedControl::new(id, id, items, self.selected[group])
                    .theme(Theme::dark(Density::Touch))
                    .spacing(3., 6.)
                    .icon("auto", "M1 1L21 21")
                    .min_item_width(66.)
                    .focus_handle(&self.focus[group])
                    .disabled(self.disabled)
                    .on_change(move |i, _, app| {
                        entity.update(app, |s, cx| {
                            s.selected[group] = i;
                            s.changes += 1;
                            cx.notify()
                        })
                    }),
            );
        }
        panel
    }
}

#[test]
fn segments_have_independent_hit_targets_and_keyboard_selection() {
    let mut cx = TestAppContext::new(640., 300.);
    let view = cx.new_entity(|_| Choices::default());
    cx.mount_root_view(&view);
    let snap = cx.render_frame().unwrap();
    let first = snap.bounds("design:auto").unwrap();
    let next = snap.bounds("design:2D").unwrap();
    let last = snap.bounds("output:3D").unwrap();
    assert!(next.size.y >= 44. && next.size.x >= 66.);
    assert!(first.size.x > next.size.x);
    // Layout rounds the start and end of intrinsic-width labels to device pixels.
    let gap = next.origin.x - first.origin.x - first.size.x;
    assert!((gap - 6.).abs() <= 1., "gap: {gap}");
    assert!(last.origin.y >= first.origin.y + first.size.y);
    assert!(cx.click(last.origin.x + 2., last.origin.y + 2.));
    assert_eq!(cx.read_entity(&view, |s| s.selected), [0, 2]);
    let snap = cx.render_frame().unwrap();
    assert_eq!(snap.bounds("output:3D").unwrap(), last);
    let selected = snap
        .a11y_tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::RadioButton && node.value() == Some("selected"))
        .count();
    assert_eq!(selected, 2);
    assert!(cx.key_down("arrowright", Modifiers::empty()));
    assert_eq!(cx.read_entity(&view, |s| s.selected), [0, 0]);
    cx.render_frame().unwrap();
    assert!(cx.key_down("arrowleft", Modifiers::empty()));
    assert_eq!(cx.read_entity(&view, |s| s.selected), [0, 2]);
    cx.render_frame().unwrap();
    assert!(cx.key_down("home", Modifiers::empty()));
    assert_eq!(cx.read_entity(&view, |s| s.selected), [0, 0]);
    cx.render_frame().unwrap();
    assert!(cx.key_down("end", Modifiers::empty()));
    assert_eq!(cx.read_entity(&view, |s| s.selected), [0, 2]);
    cx.render_frame().unwrap();
    assert!(!cx.key_down("arrowright", Modifiers::CONTROL));
    assert!(cx.click(next.origin.x + 4., next.origin.y + 2.));
    cx.render_frame().unwrap();
    cx.click(next.origin.x + 4., next.origin.y + 2.);
    assert_eq!(
        cx.read_entity(&view, |s| (s.selected, s.changes)),
        ([1, 2], 6)
    );
    cx.update_entity(&view, |s, cx| {
        s.disabled = true;
        cx.notify()
    });
    cx.render_frame().unwrap();
    cx.click(first.origin.x + 5., first.origin.y + 3.);
    assert!(!cx.key_down("home", Modifiers::empty()));
    assert_eq!(cx.read_entity(&view, |s| s.selected), [1, 2]);
}
