//! Native input contracts, exercised only with in-process focus and text events.
use jian_kit::{Input, InputState, TextArea, TextAreaState};
use jian_ui::{prelude::*, TestAppContext};

struct Form(Entity<InputState>, Entity<TextAreaState>);

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(Input::new("one", self.0.clone()))
            .child(TextArea::new("two", self.1.clone()))
    }
}

#[test]
fn one_commit_one_field_one_undo() {
    let mut cx = TestAppContext::new(440., 300.);
    let first = cx.new_entity(|_| InputState::new("旧"));
    let second = cx.new_entity(|_| TextAreaState::new("notes"));
    let form = cx.new_entity(|_| Form(first.clone(), second.clone()));
    cx.render_view(&form).unwrap();
    cx.click_on("one").unwrap();
    assert!(cx.key_down("a", Modifiers::CONTROL));
    cx.window.set_ime_preedit(Some("jia".into()));
    assert!(cx.text_input("甲\t乙\r\n丙\r丁"));
    assert_eq!(cx.window.ime_preedit(), None);
    assert_eq!(first.read(&cx.app).value(), "甲 乙 丙 丁");
    assert_eq!(second.read(&cx.app).value(), "notes");
    assert!(cx.window.is_focused(first.read(&cx.app).focus_handle()));
    assert!(cx.key_down("z", Modifiers::META));
    assert_eq!(first.read(&cx.app).value(), "旧");
    assert_eq!(first.read(&cx.app).selection_utf16(), (0, 1));
    assert!(cx.key_down("z", Modifiers::SHIFT | Modifiers::META));
    assert_eq!(first.read(&cx.app).value(), "甲 乙 丙 丁");
    cx.window.set_ime_preedit(Some("pending".into()));
    assert!(cx.key_down("tab", Modifiers::empty()));
    assert_eq!(cx.window.ime_preedit(), None);
    assert!(cx.window.is_focused(second.read(&cx.app).focus_handle()));
    assert!(cx.text_input("甲\t乙\r\n丙\r丁"));
    assert_eq!(second.read(&cx.app).value(), "notes甲\t乙\n丙\n丁");
    assert!(cx.key_down("z", Modifiers::CONTROL));
    assert_eq!(second.read(&cx.app).value(), "notes");
    assert!(cx.key_down("tab", Modifiers::SHIFT));
    for name in [
        "arrowup",
        "arrowdown",
        "pageup",
        "pagedown",
        "escape",
        "F12",
        "shift",
    ] {
        cx.key_down(name, Modifiers::empty());
        assert_eq!(first.read(&cx.app).value(), "甲 乙 丙 丁");
    }
    assert!(cx.key_down("space", Modifiers::empty()));
    assert_eq!(first.read(&cx.app).value(), "甲 乙 丙 丁 ");
}

#[test]
fn move_select_and_delete_a_whole_grapheme_in_utf16() {
    for cluster in ["图", "😀", "e\u{301}", "🇨🇳", "👩‍💻", "👍🏽", "👨‍👩‍👧‍👦"]
    {
        let mut st = InputState::new(format!("A{cluster}B"));
        st.move_left(false);
        st.move_left(true);
        assert_eq!(st.selected_text(), cluster);
        st.backspace();
        assert_eq!(st.value(), "AB");
        assert!(st.undo());
        st.move_left(false);
        assert_eq!(st.selection_utf16(), (1, 1));
        st.move_right(false);
        let end = 1 + cluster.encode_utf16().count() as u32;
        assert_eq!(st.selection_utf16(), (end, end));
        st.backspace();
        assert_eq!(st.value(), "AB");
        st.undo();
        st.move_left(false);
        st.delete_forward();
        assert_eq!(st.value(), "AB");
        st.undo();
        st.insert_str("新");
        assert!(!st.redo());
    }
}

#[test]
fn wrap_does_not_split_clusters_or_leave_an_invalid_selection() {
    let area = TextAreaState::new("1234567👩‍💻e\u{301}").with_wrap_columns(8);
    assert_eq!(area.wrapped_lines(), ["1234567👩‍💻", "e\u{301}"]);
    let mut input = InputState::new("A👩‍💻B");
    input.set_selection_utf16(3, 3);
    assert_eq!(input.selection_utf16(), (1, 1));
    input.delete_forward();
    assert_eq!(input.value(), "AB");
    input.set_value("A");
    assert!(!input.undo());
}
