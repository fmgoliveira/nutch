//! The popups that are there to be used (D52 to D54): a login code, a
//! screenshot and a timer that ran out. Their time waits while the pointer is
//! on them, a left click uses them and any other closes them.

use std::sync::Arc;

use nutch_core::activity::{self, Kind, Payload, Secret};
use nutch_core::codes;
use nutch_core::store::Pixels;

use super::App;

/// How long a code's popup says that it was copied.
const COPIED_MS: u64 = 1000;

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
            (
                Kind::LoginCode,
                Payload::Code {
                    code,
                    from,
                    copied: false,
                },
            ) => self.copy_code(code, from),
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

    /// Shows the code of a notification in place of its toast (D52). `false`
    /// when there is none, or codes are off.
    pub(super) fn offer_code(&mut self, title: &str, body: &str, app: &str) -> bool {
        if !self.config.widgets.codes.enabled
            || activity::rules(Kind::LoginCode, &self.config).is_none()
        {
            return false;
        }
        let Some(code) = codes::find(title, body) else {
            return false;
        };
        // Windows and the phone tell of the same message: once is enough.
        if self.codes.take(&code, self.now_ms()) {
            let from = codes::sender(&code, title, app).to_owned();
            let code = Secret(code);
            let copied = false;
            self.activity(Kind::LoginCode, Payload::Code { code, from, copied });
        }
        true
    }

    /// Copies the code and says so for a moment. The code is never logged.
    fn copy_code(&mut self, code: Secret, from: String) {
        if let Err(err) = nutch_providers::write_clipboard(&code.0, true) {
            log::warn!("codes: the clipboard did not take the code: {err}");
            return;
        }
        let copied = true;
        let payload = Payload::Code { code, from, copied };
        let now = self.now_ms();
        let lasting = Some(COPIED_MS);
        if self
            .scheduler
            .push_for(now, Kind::LoginCode, payload, lasting, &self.config)
        {
            self.activity_changed();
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
