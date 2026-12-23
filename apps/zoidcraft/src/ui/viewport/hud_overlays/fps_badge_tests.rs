#![cfg(test)]

use super::*;

#[test]
pub(crate) fn paused_fps_badge_shows_neutral_render_time() {
    let (label, color) = fps_badge_display(192.3, 5.2, 60.0, false);
    assert_eq!(label, "192.3 ms render");
    assert_eq!(color, Color32::from_rgb(0xcc, 0xcc, 0xcc));
}

#[test]
pub(crate) fn playing_fps_badge_keeps_realtime_warning() {
    let (label, color) = fps_badge_display(192.3, 5.2, 60.0, true);
    assert_eq!(label, "5.2 fps · 192.3 ms (not realtime)");
    assert_eq!(color, Color32::from_rgb(0xf8, 0x71, 0x71));
}
