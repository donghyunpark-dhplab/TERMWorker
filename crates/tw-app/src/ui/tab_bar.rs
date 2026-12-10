//! The tab bar: the sidebar toggle, `+`, then one tab per session (state dot, kind icon, title).
//! A tab that waits for an answer gets a yellow mark and a tab that is logging a red one, at its top
//! right corner.

use eframe::egui::{self, Rect, Ui};
use tw_core::transport::LinkState;
use tw_model::profiles::ConnectionKind;
use worker_ui::icons::ICON_SMALL;
use worker_ui::tabs::{tab_strip, Tab, TAB_MAX_WIDTH};
use worker_ui::widgets::{icon_only_button, state_color, StateColor};

use crate::i18n::{t, tf};
use crate::icons::{kind_icon, Icon};
use crate::tab::{kind_name, link_label};

/// What the bar needs to know about a tab.
#[derive(Debug, Clone)]
pub struct TabItem {
    pub title: String,
    pub kind: ConnectionKind,
    pub link: LinkState,
    /// A password or host-key question waits in this tab.
    pub attention: bool,
    pub recording: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabAction {
    Select(usize),
    Close(usize),
    New,
    ToggleSidebar,
}

/// Tab names are unique (TAB-4): a repeated name gets " (2)", " (3)" ...
pub fn unique_names(titles: &[String]) -> Vec<String> {
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut names: Vec<String> = Vec::with_capacity(titles.len());
    for title in titles {
        let n = seen.entry(title.as_str()).or_insert(0);
        *n += 1;
        names.push(if *n == 1 { title.clone() } else { format!("{title} ({n})") });
    }
    names
}

pub fn dot_state(link: LinkState) -> StateColor {
    match link {
        LinkState::Connected => StateColor::Green,
        LinkState::Connecting | LinkState::Reconnecting => StateColor::Yellow,
        LinkState::Disconnected => StateColor::Gray,
    }
}

/// What `show` drew, for the screen tests.
pub struct TabBarOut {
    pub actions: Vec<TabAction>,
    #[cfg(test)]
    pub tabs: Vec<Rect>,
}

pub fn show(ui: &mut Ui, items: &[TabItem], active: Option<usize>, sidebar_open: bool) -> TabBarOut {
    let mut actions = Vec::new();
    let titles: Vec<String> = items.iter().map(|i| i.title.clone()).collect();
    let names = unique_names(&titles);
    #[cfg(test)]
    let mut tabs_rects = Vec::new();
    ui.horizontal(|ui| {
        let toggle_tip = if sidebar_open { t("sidebar.hide_tip") } else { t("sidebar.show_tip") };
        let toggle_tip = tf("common.shortcut_tip", &[("action", toggle_tip), ("key", "Ctrl+Shift+B")]);
        if icon_only_button(ui, Icon::PanelLeft, ICON_SMALL, &toggle_tip).clicked() {
            actions.push(TabAction::ToggleSidebar);
        }
        let new_tip = tf("common.shortcut_tip", &[("action", t("common.btn_new_session")), ("key", "Ctrl+Shift+T")]);
        if icon_only_button(ui, Icon::Plus, ICON_SMALL, &new_tip).clicked() {
            actions.push(TabAction::New);
        }
        let tabs: Vec<Tab<'_>> = items
            .iter()
            .zip(&names)
            .map(|(item, name)| {
                Tab::new(name)
                    .icon(kind_icon(item.kind), Some(kind_name(item.kind)))
                    .state(dot_state(item.link), Some(link_label(item.link)))
            })
            .collect();
        let strip = tab_strip(ui, "tabs", &tabs, active, TAB_MAX_WIDTH, t("tab.close_tip"));
        if let Some(i) = strip.selected {
            actions.push(TabAction::Select(i));
        }
        if let Some(i) = strip.closed {
            actions.push(TabAction::Close(i));
        }
        // Middle click closes (0.3.2).
        let middle = ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Middle));
        if middle {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if let Some(i) = strip.tabs.iter().position(|r| r.contains(pos) && strip.inner.contains(pos)) {
                    actions.push(TabAction::Close(i));
                }
            }
        }
        // Marks at the top right corner of a tab.
        for (item, rect) in items.iter().zip(&strip.tabs) {
            if !strip.inner.intersects(*rect) {
                continue;
            }
            let mut x = rect.right() - 4.0;
            for (on, color, tip) in [
                (item.attention, state_color(StateColor::Yellow), t("tab.attention_tip")),
                (item.recording, state_color(StateColor::Red), t("tab.rec_tip")),
            ] {
                if !on {
                    continue;
                }
                let center = egui::pos2(x, rect.top() + 4.0);
                let clip = ui.painter().with_clip_rect(strip.inner);
                clip.circle_filled(center, 3.0, color);
                let hit = Rect::from_center_size(center, egui::vec2(8.0, 8.0));
                let resp =
                    ui.interact(hit, egui::Id::unique(("tab-mark", tip, hit.min.x as i32)), egui::Sense::hover());
                if strip.inner.contains(center) {
                    resp.on_hover_text(tip);
                }
                x -= 9.0;
            }
        }
        #[cfg(test)]
        {
            tabs_rects = strip.tabs.clone();
        }
    });
    TabBarOut {
        actions,
        #[cfg(test)]
        tabs: tabs_rects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_titles_get_a_number() {
        let titles: Vec<String> = ["COM3", "router", "COM3", "COM3", "router"].iter().map(|s| s.to_string()).collect();
        assert_eq!(unique_names(&titles), ["COM3", "router", "COM3 (2)", "COM3 (3)", "router (2)"]);
    }

    #[test]
    fn dots_follow_the_link() {
        assert_eq!(dot_state(LinkState::Connected), StateColor::Green);
        assert_eq!(dot_state(LinkState::Reconnecting), StateColor::Yellow);
        assert_eq!(dot_state(LinkState::Disconnected), StateColor::Gray);
    }
}
