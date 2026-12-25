//! The popups that are there to be used (D52 to D54): a login code, a
//! screenshot and a timer that ran out. Their time waits while the pointer is
//! on them, a left click uses them and any other closes them.

use std::sync::Arc;

use nutch_core::activity::{Kind, Payload};
use nutch_core::store::Pixels;

use super::App;

impl App {
    /// Stops the time of a popup while it is pointed at or dragged from.
    pub(super) fn watch_popup(&mut self) {
        let waits = self.scheduler.current().is_some_and(|a| a.waits());
        let used = |w: &crate::island_window::IslandWindow| {
            w.interactive_popup() && w.state.pointer_over()
        };
        let held = waits && (self.dragging_out || self.islands.iter().any(used));
        let now = self.now_ms();
        if self.scheduler.hold(now, held) {
            self.arm_activity();
        }
    }

    pub(super) fn close_popup(&mut self) {
        let kind = self.scheduler.current().map(|activity| activity.kind);
        if let Some(kind) = kind.filter(|kind| kind.is_interactive()) {
            self.finish_popup(kind);
        }
    }

    pub(super) fn finish_popup(&mut self, kind: Kind) {
        let now = self.now_ms();
        if self.scheduler.finish(now, kind) {
            self.activity_changed();
        }
    }

    /// The popup that shows was clicked.
    pub(super) fn use_popup(&mut self) {
        let Some(activity) = self.scheduler.current() else {
            return;
        };
        match (activity.kind, activity.payload.clone()) {
            (Kind::LoginCode, Payload::Code { copied: false, .. }) => self.close_popup(),
            (Kind::Screenshot, Payload::Shot { path, .. }) => {
                self.close_popup();
                self.shelve(vec![(path, false)]);
            }
            (Kind::TimerDone, _) => {
                self.close_popup();
                self.timer_popup_used();
            }
            _ => self.close_popup(),
        }
    }

    /// The path of the screenshot whose popup shows.
    pub(super) fn popup_shot(&self) -> Option<String> {
        match &self.scheduler.current()?.payload {
            Payload::Shot { path, .. } => Some(path.clone()),
            _ => None,
        }
    }

    pub(super) fn on_screenshot(&mut self, path: String, picture: Option<Arc<Pixels>>) {
        self.activity(Kind::Screenshot, Payload::Shot { path, picture });
    }
}
