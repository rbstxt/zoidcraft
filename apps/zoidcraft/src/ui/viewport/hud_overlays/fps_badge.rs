use super::*;

pub(crate) fn record_frame_time(state: &mut ViewportState, ui: &Ui) {
    let (unstable_dt, now_sec) = ui.input(|i| (i.unstable_dt, i.time));
    let dt_sec = if unstable_dt.is_finite() && unstable_dt > 1e-4 && unstable_dt < 1.0 {
        f64::from(unstable_dt)
    } else if let Some(prev) = state.last_frame_time_sec {
        let d = now_sec - prev;
        if d.is_finite() && d > 1e-4 && d < 1.0 {
            d
        } else {
            1.0 / 60.0
        }
    } else {
        1.0 / 60.0
    };
    state.last_frame_time_sec = Some(now_sec);
    let ms = (dt_sec * 1000.0).clamp(0.5, 500.0) as f32;
    if state.last_frame_times.len() >= MAX_FPS_SAMPLES {
        state.last_frame_times.pop_front();
    }
    state.last_frame_times.push_back(ms);
}

pub(crate) fn average_frame_ms_and_fps(samples: &VecDeque<f32>) -> (f32, f32) {
    if samples.is_empty() {
        return (16.7, 60.0);
    }
    let sum: f32 = samples.iter().copied().sum();
    let avg_ms = (sum / samples.len() as f32).max(0.5);
    let fps = (1000.0 / avg_ms).clamp(0.0, 999.9);
    (avg_ms, fps)
}

/// Label and status color for the canonical viewport FPS badge. Paused playback reports the
/// last render cost as neutral information instead of warning about a meaningless low FPS.
pub(super) fn fps_badge_display(
    avg_ms: f32,
    fps: f32,
    target_fps: f32,
    playing: bool,
) -> (String, Color32) {
    if !playing {
        return (
            format!("{avg_ms:.1} ms render"),
            Color32::from_rgb(0xcc, 0xcc, 0xcc),
        );
    }
    let not_realtime = fps < target_fps * 0.85;
    let label = if not_realtime {
        format!("{fps:.1} fps · {avg_ms:.1} ms (not realtime)")
    } else {
        format!("{fps:.1} fps · {avg_ms:.1} ms")
    };
    let color = if fps >= 50.0 {
        Color32::from_rgb(0x86, 0xef, 0xac)
    } else if fps >= 28.0 {
        Color32::from_rgb(0xfd, 0xe0, 0x47)
    } else {
        Color32::from_rgb(0xf8, 0x71, 0x71)
    };
    (label, color)
}
