//! The application's Rust UI, shared by the native and TSX entry points.

use nsh_base::{button, theme};
use nsh_core::prelude::*;
// use nsh_ui_mobile::{Button, ButtonEvent, ButtonProps, SafeAreaView, SafeAreaViewProps};

/// The components available to the TSX entry through `app/native`.
#[native_module("app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The application's root component.
#[component]
pub fn App() -> impl IntoElement {
    let count = signal(0_u32);
    view()
        .flex_1()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(
            // SafeAreaView::element(SafeAreaViewProps::default())
            view()
                //
                .flex_1()
                .child(
                    view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_4()
                        .child(text(move || format!("Count: {}", count.get())).text_size(px(28.0)))
                        .child(
                            button()
                                //
                                .child(text("Tap")), // Button::element(ButtonProps {
                                                     //     title: "Tap".into(),
                                                     //     ..ButtonProps::default()
                                                     // })
                                                     // .on_event(move |_: &ButtonEvent| count.update(|value| *value += 1)),
                        ),
                ),
        )
}
