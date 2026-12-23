use super::*;

pub(crate) const MOTION_PATH_MAX_SAMPLES: usize = 1500;

pub(crate) const MOTION_PATH_MAX_TICKS: usize = 900;

pub(crate) const MOTION_PATH_DRAG_THRESHOLD_PX: f32 = 3.0;

pub(crate) const MOTION_PATH_CLIP_NEAR_W_EPS: f32 = 1e-4;

pub(crate) const MOTION_PATH_CLIP_XY_GUARD: f32 = 8.0;

pub(crate) const COLOR_MOTION_PATH_LINE: Color32 = Color32::from_rgb(0x9f, 0xd8, 0xff);

pub(crate) const COLOR_MOTION_PATH_OUTLINE: Color32 =
    Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 184);

pub(crate) const COLOR_MOTION_KEY_FILL: Color32 =
    Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 155);

pub(crate) const COLOR_MOTION_TANGENT: Color32 = Color32::from_rgb(0xff, 0xd3, 0x6b);

pub(crate) const COLOR_MOTION_PLAYHEAD: Color32 = Color32::WHITE;

pub(crate) struct MotionPathKeyframe {
    pub(crate) frame: f64,
    pub(crate) value: Vec3,
    pub(crate) tween: u16,
    pub(crate) control_points: [[f64; 2]; 2],
    pub(crate) continuous_tangent: bool,
}

pub(crate) struct MotionPathTarget {
    pub(crate) clip_id: String,
    pub(crate) target_id: String,
    pub(crate) frame_offset: f64,
    pub(crate) clip_length: f64,
    pub(crate) is_3d: bool,
    pub(crate) locked: bool,
    pub(crate) parent_id: Option<String>,
    pub(crate) parent_world: Mat4,
    pub(crate) keyframes: Vec<MotionPathKeyframe>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SceneLayer2DTransform {
    pub(crate) is_identity: bool,
    pub(crate) position: GeomVec2,
    pub(crate) scale: GeomVec2,
    pub(crate) anchor: GeomVec2,
    pub(crate) rotation: f32,
}

impl SceneLayer2DTransform {
    pub(crate) const IDENTITY: Self = Self {
        is_identity: true,
        position: GeomVec2::ZERO,
        scale: GeomVec2::ONE,
        anchor: GeomVec2::ZERO,
        rotation: 0.0,
    };

    pub(crate) fn from_clip(clip: &SessionClip, local_frame: f64) -> Self {
        let position = clip.properties.get("position").map_or(GeomVec2::ZERO, |p| {
            eval_prop_vec2(p, local_frame, GeomVec2::ZERO)
        });
        let scale = clip.properties.get("scale").map_or(GeomVec2::ONE, |p| {
            eval_prop_vec2(p, local_frame, GeomVec2::ONE)
        });
        let anchor = clip.properties.get("anchor").map_or(GeomVec2::ZERO, |p| {
            eval_prop_vec2(p, local_frame, GeomVec2::ZERO)
        });
        let rotation = clip
            .properties
            .get("rotation")
            .map_or(0.0, |p| eval_prop_scalar(p, local_frame, 0.0) as f32);
        let is_identity = position.x.abs() <= 1e-4
            && position.y.abs() <= 1e-4
            && (scale.x - 1.0).abs() <= 1e-4
            && (scale.y - 1.0).abs() <= 1e-4
            && anchor.x.abs() <= 1e-4
            && anchor.y.abs() <= 1e-4
            && rotation.abs() <= 1e-5;
        Self {
            is_identity,
            position,
            scale,
            anchor,
            rotation,
        }
    }

    pub(crate) fn apply_to_canvas_point(&self, pt: Pos2, canvas_rect: Rect, ratio: f32) -> Pos2 {
        if self.is_identity {
            return pt;
        }
        let safe_ratio = ratio.max(1e-4);
        let center = canvas_rect.center();
        let lx = (pt.x - center.x) / safe_ratio;
        let ly = -(pt.y - center.y) / safe_ratio;
        let sx = (lx - self.anchor.x) * self.scale.x;
        let sy = (ly - self.anchor.y) * self.scale.y;
        let (sr, cr) = self.rotation.sin_cos();
        let seq_x = self.position.x + sx * cr - sy * sr;
        let seq_y = self.position.y + sx * sr + sy * cr;
        layer_2d_to_screen(GeomVec2::new(seq_x, seq_y), canvas_rect, safe_ratio)
    }

    pub(crate) fn unapply_from_canvas_point(
        &self,
        pt: Pos2,
        canvas_rect: Rect,
        ratio: f32,
    ) -> Option<Pos2> {
        if self.is_identity {
            return Some(pt);
        }
        if self.scale.x.abs() <= 1e-5 || self.scale.y.abs() <= 1e-5 {
            return None;
        }
        let safe_ratio = ratio.max(1e-4);
        let center = canvas_rect.center();
        let seq_x = (pt.x - center.x) / safe_ratio - self.position.x;
        let seq_y = -(pt.y - center.y) / safe_ratio - self.position.y;
        let (sr, cr) = (-self.rotation).sin_cos();
        let rx = seq_x * cr - seq_y * sr;
        let ry = seq_x * sr + seq_y * cr;
        let lx = rx / self.scale.x + self.anchor.x;
        let ly = ry / self.scale.y + self.anchor.y;
        Some(layer_2d_to_screen(
            GeomVec2::new(lx, ly),
            canvas_rect,
            safe_ratio,
        ))
    }
}

pub(crate) struct MotionPathTangentVisual {
    pub(crate) is_out: bool,
    pub(crate) screen: Pos2,
    pub(crate) is_bezier: bool,
    pub(crate) neighbor_screen: Pos2,
    pub(crate) neighbor_frame: f64,
    pub(crate) neighbor_tween: u16,
    pub(crate) neighbor_cp: [[f64; 2]; 2],
    pub(crate) neighbor_continuous: bool,
    pub(crate) span: f64,
}

pub(crate) struct MotionPathKeyVisual {
    pub(crate) kidx: usize,
    pub(crate) frame: f64,
    pub(crate) value: Vec3,
    pub(crate) tween: u16,
    pub(crate) control_points: [[f64; 2]; 2],
    pub(crate) continuous_tangent: bool,
    pub(crate) parent_world: Mat4,
    pub(crate) screen: Option<Pos2>,
    pub(crate) in_handle: Option<MotionPathTangentVisual>,
    pub(crate) out_handle: Option<MotionPathTangentVisual>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MotionPathHover {
    Keyframe(usize),
    Tangent(usize, bool),
}
