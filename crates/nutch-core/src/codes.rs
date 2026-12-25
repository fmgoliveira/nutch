//! One-time codes in the text of a notification (D52). A code is never logged.

/// The code in a notification, as it is to be typed.
pub fn find(_title: &str, _body: &str) -> Option<String> {
    None
}
