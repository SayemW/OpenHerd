//! A test notification, once on each computer: the runner tells the person when an agent needs
//! them (its CLI asks something) or leaves, and a computer may keep such notifications from
//! showing until the person allows them.

use crate::paths::{path, tty};
use crate::{listen, ui};

/// The mark that this computer had its test notification.
const TESTED: &str = "notifications-tested";

/// Where the person allows notifications here, if they may have to.
fn where_to_allow() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        // `osascript`'s notifications come from Script Editor.
        return Some("allow notifications for Script Editor in System Settings › Notifications");
    }
    if cfg!(windows) {
        return Some("turn notifications on in Settings › System › Notifications");
    }
    if super::prompt::on_path("notify-send") {
        None
    } else {
        Some("install notify-send (in the libnotify package)")
    }
}

/// Sends a test notification, the first time an agent is set up on this computer, and says
/// where to allow notifications if none showed.
pub(crate) fn test_once() {
    let mark = path(&[TESTED]);
    if mark.exists() || !tty() {
        return;
    }
    let step = ui::step("Sending a test notification");
    listen::notify(
        "OpenHerd",
        "Notifications are on: one comes when your agent needs you.",
    );
    let _ = std::fs::write(&mark, "");
    step.done_as("Notifications: one comes when your agent needs you");
    if let Some(how) = where_to_allow() {
        ui::say(&format!("    If the test one didn't show, {how}."));
    }
}
