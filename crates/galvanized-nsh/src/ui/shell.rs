//! The app's shell: how the dashboard frames its content across window
//! widths. Phones keep the single column with the tab strip; desktop
//! widths take the sidebar workspace — persistent navigation beside a
//! scroll pane (ticket 010 proposal step 7, ruled Q4). The tab strip
//! carries the motion pass's sliding selection; content entrances are
//! staged here.

use nsh_base::theme;
use nsh_core::prelude::*;

use crate::{
    ui::state::{app_ui, AppUi},
    VaultPhase,
};

/// The dashboard's tabs (the three-tab split).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Contacts,
    Documents,
    Settings,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Contacts, Tab::Documents, Tab::Settings];

    fn label(self) -> &'static str {
        match self {
            Tab::Contacts => "Contacts",
            Tab::Documents => "Documents",
            Tab::Settings => "Settings",
        }
    }
}

/// Motion constants (the gallery's shared spring vocabulary, motion pass).
/// Selections settling at their rest.
pub(crate) const SETTLE: Spring = Spring {
    stiffness: 320.0,
    damping: 30.0,
    mass: 1.0,
    velocity: None,
    frame_rate: None,
};

/// A content entrance: one quick ease-out, under a quarter second.
pub(crate) const ENTER_MS: f32 = 220.0;

/// The sidebar workspace is taken at desktop widths; the phone column
/// never takes it. Reading `window()` subscribes to the window's size, so
/// the shell is made again when it crosses the threshold.
pub(crate) fn desktop() -> bool {
    window().width >= if is_desktop() { px(700.0) } else { px(900.0) }
}

/// The sidebar's fixed width (the gallery-rs shell recipe).
const SIDEBAR_W: f32 = 264.0;

/// A content entrance: opacity from 0, one ease-out ([`ENTER_MS`]);
/// direct to 1 when the OS asks for less motion.
pub(crate) fn entered(content: impl IntoElement) -> View {
    let enter = animated_value(0.0);
    if reduce_motion() {
        enter.set(1.0);
    } else {
        enter.timing(1.0, ENTER_MS, Easing::EaseOut);
    }
    view().bind_opacity(&enter).child(content)
}

/// The dashboard's root: shell laid out for the window width over the
/// active tab's content. Only the pane scrolls — the strip / sidebar stay
/// put (step 7: scroll the region that overflows).
pub(crate) fn dashboard_shell(content: View) -> View {
    let active_tab = super::state::app_ui().active_tab;
    let phone_content = content.clone();
    view().flex_1().child(
        // `when` takes the function item itself: `desktop` is read
        // reactively (a bare `desktop()` call would freeze the branch
        // at the first build, before the window has a real size).
        when(desktop, move || desktop_shell(active_tab, content.clone()))
            .otherwise(move || phone_shell(active_tab, phone_content.clone())),
    )
}

/// The desktop shell: the sidebar workspace — fixed-width navigation with
/// a hairline divider beside the work pane, scroll only on the pane.
fn desktop_shell(active_tab: Signal<Tab>, content: View) -> View {
    view()
        .flex_1()
        .flex_row()
        .gap_4()
        .child(
            view()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(sidebar(active_tab).flex_1())
                .child(lock_footer()),
        )
        .child(
            // The pane's page padding rides inside the scroll region.
            scroll()
                .flex_1()
                .min_w(px(0.0))
                .child(view().gap_4().px_6().py_5().child(content)),
        )
}

fn phone_shell(active_tab: Signal<Tab>, content: View) -> View {
    view()
        .flex_1()
        .flex_col()
        .gap_4()
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(tab_strip(active_tab).flex_1())
                .child(super::controls::Button::secondary("Lock", move || lock())),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .child(view().gap_4().px_6().py_5().child(content)),
        )
}

/// Lock the session: drop the unlocked vault and return to the unlock
/// screen. (Caveat surfaced to Nick: the sync engine keeps running until
/// an engine-shutdown hook exists — this is a UI-level lock.)
fn lock() {
    let AppUi {
        vault_session,
        identity,
        vault_phase,
        ..
    } = app_ui();
    vault_session.set(None);
    identity.set(String::new());
    vault_phase.set(VaultPhase::Unlock);
}

/// The sidebar's footer: the lock control, under a hairline divider.
fn lock_footer() -> View {
    view()
        .pt_2()
        .border_t_1()
        .border_color(move || theme().border)
        .child(super::controls::Button::secondary("Lock", move || lock()).flex_1())
}

/// The phone shell: the single column — the tab strip pinned above the
/// scrolling content.
fn phone_shell(active_tab: Signal<Tab>, content: View) -> View {
    view()
        .flex_1()
        .flex_col()
        .gap_4()
        .child(tab_strip(active_tab))
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .child(view().gap_4().px_6().py_5().child(content)),
        )
}

/// The desktop navigation: one 36-pt row per tab, hover fill, the accent
/// selection bar on the chosen row, `role="tab"` + selected state.
fn sidebar(active_tab: Signal<Tab>) -> View {
    view()
        .w(px(SIDEBAR_W))
        .flex_col()
        .gap_1()
        .py_2()
        .border_r_1()
        .border_color(move || theme().border)
        .role(AccessibilityRole::Tablist)
        // The brand block: name over its caption, then a hairline gap.
        .child(
            view()
                .flex_col()
                .gap_1()
                .px_2()
                .pb_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_full()
                                .bg(move || theme().primary),
                        )
                        .child(
                            text("GalvaniZed")
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().foreground),
                        ),
                )
                .child(
                    text("P2P vault + documents")
                        .text_size(px(11.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .children(Tab::ALL.iter().map(move |tab| {
            let tab = *tab;
            let selected = move || active_tab.get() == tab;
            view()
                .h(px(36.0))
                .flex_row()
                .items_center()
                .rounded_md()
                .px_2()
                .role(AccessibilityRole::Tab)
                .accessibility_state(move || AccessibilityState {
                    selected: selected(),
                    ..AccessibilityState::default()
                })
                .on_press(move || active_tab.set(tab))
                .child(
                    // The selection bar: a spine row, accent bar on the
                    // chosen one.
                    view()
                        .w(px(2.0))
                        .h(px(18.0))
                        .rounded_full()
                        .mr_2()
                        .bg(move || {
                            if selected() {
                                theme().primary
                            } else {
                                theme().border.opacity(0.0)
                            }
                        }),
                )
                .child(
                    text(tab.label())
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if selected() {
                                theme().foreground
                            } else {
                                theme().muted_foreground
                            }
                        }),
                )
                .hover(move |s| {
                    s.bg(move || {
                        if selected() {
                            theme().secondary
                        } else {
                            theme().accent.opacity(0.35)
                        }
                    })
                })
        }))
}

/// The dashboard's tab strip: a muted track whose segments press open one
/// tab's content, with one sliding selection — a measured track width, an
/// indicator that starts where it lands and springs from there (`SETTLE`)
/// when the selection moves (motion pass; reduced motion jumps).
pub(crate) fn tab_strip(active_tab: Signal<Tab>) -> View {
    let width = signal(0.0_f32);
    let segment = computed(move || (width.get() - 8.0) / Tab::ALL.len() as f32);
    // Indicator's offset: the first place jumps, later moves spring.
    let x = animated_value(0.0);
    let placed = stored(false);
    let reduce = reduce_motion();
    effect(move || {
        let index = Tab::ALL
            .iter()
            .position(|tab| *tab == active_tab.get())
            .unwrap_or(0);
        let to = index as f32 * segment.get();
        if width.get() <= 0.0 {
            return;
        }
        if placed.replace(true) && !reduce {
            x.spring(to, SETTLE);
        } else {
            x.set(to);
        }
    });
    view()
        .on_layout(move |frame: &Bounds<Points>| width.set(frame.size.width.0))
        .h(px(34.0))
        .flex_row()
        .p_1()
        .rounded_md()
        .bg(move || theme().muted)
        .role(AccessibilityRole::Tablist)
        // The sliding selection: one pill, pointer-transparent.
        .child(
            view()
                .absolute()
                .top(px(4.0))
                .left(px(4.0))
                .bottom(px(4.0))
                .w(move || px(segment.get().max(0.0)))
                .rounded(px(13.0))
                .bg(move || theme().background)
                .pointer_events(PointerEvents::None)
                .bind_translate_x(&x),
        )
        .children(Tab::ALL.iter().map(move |tab| {
            let tab = *tab;
            let is_selected = move || active_tab.get() == tab;
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .justify_center()
                .rounded_md()
                .role(AccessibilityRole::Tab)
                .accessibility_state(move || AccessibilityState {
                    selected: is_selected(),
                    ..AccessibilityState::default()
                })
                .hover(move |s| {
                    s.bg(move || {
                        if is_selected() {
                            theme().background
                        } else {
                            theme().accent.opacity(0.35)
                        }
                    })
                })
                .active(move |s| s.scale(0.98))
                .on_press(move || active_tab.set(tab))
                .child(
                    text(tab.label())
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if is_selected() {
                                theme().foreground
                            } else {
                                theme().muted_foreground
                            }
                        }),
                )
        }))
}
