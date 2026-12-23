use super::*;

/// Stateful stereo Audio Level Meter holding RMS & nonlinear peak-hold decay (Spec 01 §1.7).
#[derive(Debug, Clone, Copy, Default)]
pub struct AudioMeterState {
    /// Current combined 1024-sample normalized RMS `[0.0, 1.0]`.
    pub rms: f32,
    /// Decaying combined peak-hold level `[0.0, 1.0]`.
    pub peak_hold: f32,
    /// Left-channel normalized RMS `[0.0, 1.0]`.
    pub rms_l: f32,
    /// Right-channel normalized RMS `[0.0, 1.0]`.
    pub rms_r: f32,
    /// Left-channel decaying peak-hold `[0.0, 1.0]`.
    pub peak_hold_l: f32,
    /// Right-channel decaying peak-hold `[0.0, 1.0]`.
    pub peak_hold_r: f32,
}

impl AudioMeterState {
    /// Updates meter with latest `(rms, max_sample)` applying Spec 01 §1.7 nonlinear decay:
    /// `peak_{t+1} = max(max_sample, peak_t - 0.01 / exp(peak_t))`.
    pub fn update(&mut self, rms: f32, max_sample: f32) {
        let r = rms.clamp(0.0, 1.0);
        let m = max_sample.clamp(0.0, 1.0);
        self.rms = r;
        self.rms_l = r;
        self.rms_r = r;
        let decayed = (self.peak_hold - 0.01 / self.peak_hold.exp()).max(0.0);
        self.peak_hold = m.max(decayed);
        self.peak_hold_l = self.peak_hold;
        self.peak_hold_r = self.peak_hold;
    }

    /// Updates stereo L/R audio level meter with `dt`-scaled nonlinear peak-hold decay.
    pub fn update_stereo(&mut self, rms_l: f32, rms_r: f32, dt: f32) {
        let l = rms_l.clamp(0.0, 1.0);
        let r = rms_r.clamp(0.0, 1.0);
        let frames = (dt.clamp(0.0, 0.25) * 60.0).max(0.0);
        self.rms_l = l;
        self.rms_r = r;
        self.rms = l.max(r);
        let decayed_l = (self.peak_hold_l - (0.01 * frames) / self.peak_hold_l.exp()).max(0.0);
        let decayed_r = (self.peak_hold_r - (0.01 * frames) / self.peak_hold_r.exp()).max(0.0);
        self.peak_hold_l = l.max(decayed_l);
        self.peak_hold_r = r.max(decayed_r);
        self.peak_hold = self.peak_hold_l.max(self.peak_hold_r);
    }
}

pub(super) fn paint_meter_channel(ui: &mut Ui, bar: Rect, rms: f32, peak_hold: f32) {
    let bar = snap_rect(bar);
    if bar.width() <= 1.0 || bar.height() <= 2.0 {
        return;
    }
    // Bottom-to-top RGB gradient calibrated to Zoidium's silent & active meter:
    // #009000 (0%) -> #ffff00 (88%) -> #ff0000 (100%)
    let y_split = (bar.bottom() - bar.height() * 0.88).round();
    let green = Color32::from_rgb(0x00, 0x90, 0x00);
    let yellow = Color32::from_rgb(0xff, 0xff, 0x00);
    let red = Color32::from_rgb(0xff, 0x00, 0x00);

    let mut mesh = Mesh::default();
    let bl = mesh.vertices.len() as u32;
    mesh.colored_vertex(bar.left_bottom(), green);
    let br = mesh.vertices.len() as u32;
    mesh.colored_vertex(bar.right_bottom(), green);
    let mr = mesh.vertices.len() as u32;
    mesh.colored_vertex(Pos2::new(bar.right(), y_split), yellow);
    let ml = mesh.vertices.len() as u32;
    mesh.colored_vertex(Pos2::new(bar.left(), y_split), yellow);
    mesh.add_triangle(bl, br, mr);
    mesh.add_triangle(bl, mr, ml);

    let tl = mesh.vertices.len() as u32;
    mesh.colored_vertex(bar.left_top(), red);
    let tr = mesh.vertices.len() as u32;
    mesh.colored_vertex(bar.right_top(), red);
    mesh.add_triangle(ml, mr, tr);
    mesh.add_triangle(ml, tr, tl);
    ui.painter().add(Shape::mesh(mesh));

    // Top-down dark mask (rgb(16,16,16) @ alpha 241) scaled to (1 - rms) so silent meter matches
    // Zoidium's dark-tinted silent gradient (29,16,16) -> (29,29,16) @ 88% -> (16,23,16)
    let mask_h = (bar.height() * (1.0 - rms.clamp(0.0, 1.0))).round();
    if mask_h >= 1.0 {
        let mask_rect = Rect::from_min_size(bar.left_top(), Vec2::new(bar.width(), mask_h));
        ui.painter().rect_filled(
            mask_rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(16, 16, 16, 241),
        );
    }

    // Always paint crisp unfeathered 1px #cece62 peak-hold line (rests at bar.bottom() - 1.0 when silent)
    let clamped_peak = peak_hold.clamp(0.0, 1.0);
    let py = ((bar.bottom() - 1.0) - (bar.height() - 1.0).max(0.0) * clamped_peak)
        .round()
        .min(bar.bottom() - 1.0)
        .max(bar.top());
    paint_crisp_rect_filled(
        ui.painter(),
        Rect::from_min_size(Pos2::new(bar.left(), py), Vec2::new(bar.width(), 1.0)),
        AUDIO_PEAK_YELLOW,
    );
}

/// Paints the exact `44 px` CM3 Audio Level Meter (Spec 01 §1.7).
pub fn paint_audio_meter(
    ui: &mut Ui,
    rect: Rect,
    focused: bool,
    meter: &AudioMeterState,
    theme: &Cm3Theme,
) {
    let rect = snap_rect(rect);
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, BG_TOOLBAR);

    let inner = snap_rect(rect.shrink(5.0));
    if inner.width() > 2.0 && inner.height() > 2.0 {
        let (rms_l, peak_l, rms_r, peak_r) = if meter.rms_l == 0.0
            && meter.rms_r == 0.0
            && meter.peak_hold_l == 0.0
            && meter.peak_hold_r == 0.0
            && (meter.rms > 0.0 || meter.peak_hold > 0.0)
        {
            (meter.rms, meter.peak_hold, meter.rms, meter.peak_hold)
        } else {
            (
                meter.rms_l,
                meter.peak_hold_l,
                meter.rms_r,
                meter.peak_hold_r,
            )
        };
        paint_meter_channel(ui, inner, rms_l.max(rms_r), peak_l.max(peak_r));
    }

    let border = if focused {
        theme.accent()
    } else {
        BORDER_PANEL
    };
    paint_panel_border(ui.painter(), rect, border);
}
