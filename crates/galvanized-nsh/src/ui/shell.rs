//! The app's shell for the dashboard: the tab strip (tabs, roles, states)
//! the dashboard view composes the three tabs into.

use nsh_base::theme;
use nsh_core::prelude::*;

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

/// The dashboard's tab strip: a muted track whose segments press open one
/// tab's content. The press targets carry the tab roles and selected
/// states; the selected tab is raised on the background, the others sit on
/// the track. (The one-sliding-selection recipe is the motion pass's
/// inventory line.)
pub(crate) fn tab_strip(active: Signal<Tab>) -> View {
    view()
        .flex_row()
        .p_1()
        .gap_1()
        .rounded_lg()
        .bg(move || theme().muted)
        .role(AccessibilityRole::Tablist)
        .children(Tab::ALL.iter().map(move |tab| {
            let tab = *tab;
            let is_selected = move || active.get() == tab;
            view()
                .px_3()
                .py_1()
                .rounded_md()
                .role(AccessibilityRole::Tab)
                .accessibility_state(move || AccessibilityState {
                    selected: is_selected(),
                    ..AccessibilityState::default()
                })
                .bg(move || {
                    if is_selected() {
                        theme().background
                    } else {
                        theme().muted
                    }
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
                .on_press(move || active.set(tab))
                .child(text(tab.label()).text_size(px(14.0)).text_color(move || {
                    if is_selected() {
                        theme().foreground
                    } else {
                        theme().muted_foreground
                    }
                }))
        }))
}
