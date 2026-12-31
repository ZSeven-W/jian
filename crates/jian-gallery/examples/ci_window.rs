//! Hosted Xvfb regression fixture. Refuse to create a local window.
#[cfg(all(target_os = "linux", not(target_env = "ohos"), feature = "desktop"))]
fn main() {
    let display = std::env::var("DISPLAY").expect("dedicated display");
    assert!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
            && std::env::var("JIAN_CI_DISPLAY").as_deref() == Ok(display.as_str())
            && display.starts_with(':')
            && display != ":0",
        "requires hosted Xvfb"
    );
    grid::run();
}

#[cfg(not(all(target_os = "linux", not(target_env = "ohos"), feature = "desktop")))]
fn main() {
    eprintln!("The window probe requires the hosted Linux desktop job.");
    std::process::exit(77);
}

#[cfg(all(target_os = "linux", not(target_env = "ohos"), feature = "desktop"))]
mod grid {
    use jian_ui::prelude::*;
    struct Grid {
        purple: bool,
        rounded: bool,
        single: bool,
        layer: bool,
        sequence: u32,
    }
    impl Render for Grid {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let handle = cx.entity();
            let bg = if self.purple {
                Color::rgb_u8(137, 48, 203)
            } else {
                Color::rgb_u8(16, 135, 87)
            };
            let mut content = v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap(10.)
                .bg(Color::rgb_u8(243, 245, 247))
                .on_key_down(move |event, _, app| {
                    if !event.repeat
                        && matches!(
                            event.keystroke.key.as_str(),
                            "enter" | "return" | "space" | "s" | "g" | "n"
                        )
                    {
                        handle.update(app, |grid, cx| {
                            let key = event.keystroke.key.as_str();
                            if key == "s" {
                                grid.single = !grid.single;
                            } else {
                                grid.single = false;
                                grid.purple = !grid.purple;
                            }
                            if key == "n" {
                                grid.sequence += 1;
                            }
                            grid.layer = key == "g";
                            grid.rounded = key == "space";
                            cx.notify()
                        });
                        true
                    } else {
                        false
                    }
                });
            for row in 0..10 {
                let mut r = h_flex().gap(8.);
                for col in 0..10 {
                    let n = (if self.purple { 200 } else { 100 }) + row * 10 + col + self.sequence;
                    r = r.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(72.)
                            .h(44.)
                            .when(self.rounded, |cell| cell.rounded(10.))
                            .when(self.layer && row == 0 && col == 0, |cell| {
                                cell.cache_paint(1, 1)
                            })
                            .bg(if self.single && row == 4 && col == 5 {
                                Color::rgb_u8(137, 48, 203)
                            } else {
                                bg
                            })
                            .child(text(n.to_string()).size(16.).color(Color::WHITE)),
                    );
                }
                content = content.child(r);
            }
            content
        }
    }
    pub fn run() {
        jian_gallery::desktop::run_view_with_gpu_warmup("JianHostedGrid", |host| {
            let root = host.new_entity(|_| Grid {
                purple: false,
                rounded: false,
                single: false,
                layer: false,
                sequence: 0,
            });
            host.mount_root_view(&root);
        })
        .unwrap();
    }
}
