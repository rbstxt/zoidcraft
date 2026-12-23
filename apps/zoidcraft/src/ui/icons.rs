//! Procedural CM3, Zoidium, Shape+ and list-action vector icons.

use std::f32::consts::{FRAC_PI_4, TAU};

use egui::{Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

// Procedural Vector Icon Painter (All CM3 Toolbar, Rail & Action Icons)
// ---------------------------------------------------------------------------

/// Complete set of CM3 and Zoidium vector icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cm3Icon {
    // File & History Toolbar
    New,
    Load,
    Save,
    Undo,
    Redo,
    // Elevator Rail Tabs
    Menu,
    Project,
    Sequence,
    Edit2,
    Objects,
    Fx,
    Export,
    TabRestore,
    About,
    Plugins,
    TabAssets,
    Settings,
    // Playback & Viewport Toolbar
    Camera,
    Transform,
    TransparencyGrid,
    Start,
    PrevFrame,
    Play,
    Pause,
    NextFrame,
    End,
    Loop,
    Graph,
    // Property & Tree Controls
    Stopwatch,
    KeyframeHollow,
    KeyframeSolid,
    PrevKf,
    NextKf,
    Add,
    Duplicate,
    Copy,
    Paste,
    Remove,
    Reset,
    Code,
    Eyedropper,
    Error,
    // Floating Window & Misc
    Close,
    Maximize,
    Collapse,
    PopOut,
    Eye,
    Lock,
    InterpStandard,
    InterpBezier,
    ChevronDown,
    ChevronRight,
    // List rows & overflow menus
    More,
    ArrowUp,
    ArrowDown,
    ConvertToPath,
    Solo,
    // Shape+ item kinds (Zoidium `plugins/shape-plus/editor-icons.js`, MIT)
    ShapeText,
    ShapeGroup,
    ShapeRectangle,
    ShapeEllipse,
    ShapePolystar,
    ShapePath,
    ShapeFill,
    ShapeStroke,
    ShapeGradientFill,
    ShapeGradientStroke,
    ShapeTrim,
    ShapeRepeater,
    ShapeRoundCorners,
    ShapeTwist,
    ShapeZigZag,
    ShapePuckerBloat,
    ShapeWigglePaths,
    ShapeWiggleTransform,
    ShapeTextAnimator,
    ShapeOffsetPaths,
    ShapeMergePaths,
    // 3D object kinds
    Light,
    Particles,
}

/// Maps normalized `[0, 1] x [0, 1]` coordinates into `rect`.
#[inline]
fn pt(rect: Rect, nx: f32, ny: f32) -> Pos2 {
    Pos2::new(
        rect.left() + rect.width() * nx,
        rect.top() + rect.height() * ny,
    )
}

/// Appends an unfeathered solid quad into `mesh` (zero epaint anti-alias feather bleed).
#[inline]
fn push_crisp_quad(mesh: &mut Mesh, rect: Rect, color: Color32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), color);
    mesh.colored_vertex(rect.right_top(), color);
    mesh.colored_vertex(rect.right_bottom(), color);
    mesh.colored_vertex(rect.left_bottom(), color);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);
}

/// Paints a solid axis-rotated rectangle centered at `center`.
fn paint_rotated_rect(
    painter: &Painter,
    center: Pos2,
    angle: f32,
    half_len: f32,
    half_thick: f32,
    color: Color32,
) {
    let (sin, cos) = angle.sin_cos();
    let dir = Vec2::new(cos, sin);
    let perp = Vec2::new(-sin, cos);
    let pts = vec![
        center - dir * half_len - perp * half_thick,
        center + dir * half_len - perp * half_thick,
        center + dir * half_len + perp * half_thick,
        center - dir * half_len + perp * half_thick,
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Paints a solid closed folder silhouette inside normalized bounds `[left..right] x [top..bottom]`.
fn paint_solid_folder(
    painter: &Painter,
    r: Rect,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    color: Color32,
) {
    let w = right - left;
    let h = bottom - top;
    let tab_bottom = top + h * 0.18;
    let tab = vec![
        pt(r, left, top),
        pt(r, left + w * 0.38, top),
        pt(r, left + w * 0.46, tab_bottom),
        pt(r, left, tab_bottom),
    ];
    painter.add(Shape::convex_polygon(tab, color, Stroke::NONE));
    let body = Rect::from_min_max(pt(r, left, tab_bottom - h * 0.02), pt(r, right, bottom));
    painter.rect_filled(body, CornerRadius::same(1), color);
}

/// Paints a solid tapered curved swooping arrow (left-pointing for Undo, mirrored for Redo).
fn paint_swoop_arrow(painter: &Painter, r: Rect, mirror_x: bool, color: Color32) {
    let mx = |nx: f32| if mirror_x { 1.0 - nx } else { nx };
    let qbez = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), t: f32| {
        let mt = 1.0 - t;
        let x = mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0;
        let y = mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1;
        pt(r, mx(x), y)
    };
    let head = vec![
        pt(r, mx(0.18), 0.34),
        pt(r, mx(0.47), 0.13),
        pt(r, mx(0.47), 0.54),
    ];
    painter.add(Shape::convex_polygon(head, color, Stroke::NONE));

    let o0 = (0.44, 0.25);
    let o1 = (0.98, 0.28);
    let o2 = (0.66, 0.89);
    let i0 = (0.44, 0.43);
    let i1 = (0.80, 0.46);
    let i2 = (0.54, 0.83);
    const STEPS: usize = 12;
    for s in 0..STEPS {
        let t0 = s as f32 / STEPS as f32;
        let t1 = ((s + 1) as f32 / STEPS as f32 + if s + 1 < STEPS { 0.015 } else { 0.0 }).min(1.0);
        let quad = vec![
            qbez(o0, o1, o2, t0),
            qbez(o0, o1, o2, t1),
            qbez(i0, i1, i2, t1),
            qbez(i0, i1, i2, t0),
        ];
        painter.add(Shape::convex_polygon(quad, color, Stroke::NONE));
    }
    let tip = vec![
        qbez(o0, o1, o2, 1.0),
        pt(r, mx(0.58), 0.90),
        qbez(i0, i1, i2, 1.0),
    ];
    painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
}

// ---------------------------------------------------------------------------
// Compact SVG-path stroke renderer used for the Shape+ kind icons
// ---------------------------------------------------------------------------

/// Returns the Shape+ kind icon for `kind`, matching Zoidium's `editor-icons.js` names.
#[must_use]
pub fn shape_plus_kind_icon(kind: &str) -> Option<Cm3Icon> {
    Some(match kind {
        "text" => Cm3Icon::ShapeText,
        "group" => Cm3Icon::ShapeGroup,
        "rectangle" => Cm3Icon::ShapeRectangle,
        "ellipse" => Cm3Icon::ShapeEllipse,
        "polystar" => Cm3Icon::ShapePolystar,
        "path" => Cm3Icon::ShapePath,
        "fill" => Cm3Icon::ShapeFill,
        "stroke" => Cm3Icon::ShapeStroke,
        "gradientFill" => Cm3Icon::ShapeGradientFill,
        "gradientStroke" => Cm3Icon::ShapeGradientStroke,
        "trim" => Cm3Icon::ShapeTrim,
        "repeater" => Cm3Icon::ShapeRepeater,
        "roundCorners" => Cm3Icon::ShapeRoundCorners,
        "twist" => Cm3Icon::ShapeTwist,
        "zigZag" => Cm3Icon::ShapeZigZag,
        "puckerBloat" => Cm3Icon::ShapePuckerBloat,
        "wigglePaths" => Cm3Icon::ShapeWigglePaths,
        "wiggleTransform" => Cm3Icon::ShapeWiggleTransform,
        "textAnimator" => Cm3Icon::ShapeTextAnimator,
        "offsetPaths" => Cm3Icon::ShapeOffsetPaths,
        "mergePaths" => Cm3Icon::ShapeMergePaths,
        _ => return None,
    })
}

fn svg_icon_path(icon: Cm3Icon) -> Option<&'static str> {
    Some(match icon {
        // Exact path data from Zoidium's MIT-licensed `plugins/shape-plus/editor-icons.js`.
        Cm3Icon::ShapeText => "M4 5h16M12 5v15M8 20h8M4 5v3M20 5v3",
        Cm3Icon::ShapeGroup => "M3 6h7l2 2h9v11H3Z",
        Cm3Icon::ShapeRectangle => "M4 6h16v12H4Z",
        Cm3Icon::ShapeEllipse => "M4 12a8 6.5 0 1 0 16 0a8 6.5 0 1 0-16 0Z",
        Cm3Icon::ShapePolystar => {
            "M12 3l2.6 5.6 6.1.7-4.5 4.2 1.2 6L12 16.6 6.6 19.5l1.2-6L3.3 9.3l6.1-.7Z"
        }
        Cm3Icon::ShapePath => "M5 18C8 5 16 19 19 6 M3.5 16.5h3v3h-3Z M17.5 4.5h3v3h-3Z",
        Cm3Icon::ShapeFill => "M12 3c4 5 6 8 6 11a6 6 0 0 1-12 0c0-3 2-6 6-11Z",
        Cm3Icon::ShapeStroke => "M4 18c3-7 6 2 9-4s4-7 7-8 M4 21h16",
        Cm3Icon::ShapeGradientFill => {
            "M12 3c4 5 6 8 6 11a6 6 0 0 1-12 0c0-3 2-6 6-11Z M7 14h10 M8 17h8"
        }
        Cm3Icon::ShapeGradientStroke => "M4 18c3-7 6 2 9-4s4-7 7-8 M4 21h4 M10 21h4 M16 21h4",
        Cm3Icon::ShapeTrim => {
            "M3.5 6a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0 M3.5 18a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0 M8 7.5 20 17 M8 16.5 20 7"
        }
        Cm3Icon::ShapeRepeater => "M3 10h7v7H3Z M7 7h7v7 M11 4h7v7h-4",
        Cm3Icon::ShapeRoundCorners => "M5 20V11a6 6 0 0 1 6-6h9",
        Cm3Icon::ShapeTwist => "M4 12c0-9 16-9 16 0 0 7-12 7-12 0 0-4 8-4 8 0 0 2-4 2-4 0",
        Cm3Icon::ShapeZigZag => "M2 16l4-9 4 10 4-10 4 10 4-9",
        Cm3Icon::ShapePuckerBloat => "M4 4Q12 10 20 4Q14 12 20 20Q12 14 4 20Q10 12 4 4Z",
        Cm3Icon::ShapeWigglePaths => "M2 14q3-16 7-4t7 0 6 2",
        Cm3Icon::ShapeWiggleTransform => {
            "M5 5h11v11H5Z M3 20h16M16 17l3 3-3 3M20 3v12M17 6l3-3 3 3"
        }
        Cm3Icon::ShapeTextAnimator => "M5 18L12 5l7 13M7.5 14h9 M3 21h18",
        Cm3Icon::ShapeOffsetPaths => "M3 3h18v18H3Z M8 8h8v8H8Z",
        Cm3Icon::Light => {
            "M8 13a5 5 0 1 1 8 0c-1 1.200-1.500 2-1.500 3.500h-5C9.500 15 9 14.200 8 13Z M9.500 20h5"
        }
        Cm3Icon::Particles => {
            "M5 7h2v2H5Z M12 4h2v2h-2Z M17 9h3v3h-3Z M9 11h3v3H9Z M4 16h3v3H4Z M14 16h2v2h-2Z"
        }
        Cm3Icon::ShapeMergePaths => "M3 3h12v12H3Z M9 9h12v12H9Z",
        Cm3Icon::ConvertToPath => "m4 20 3-11 9-7 6 6-7 9Z M4 20l9-9 M11 9h4v4h-4Z",
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum SvgToken {
    Cmd(char),
    Num(f64),
}

fn tokenize_svg_path(d: &str) -> Vec<SvgToken> {
    let bytes = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            out.push(SvgToken::Cmd(b as char));
            i += 1;
            continue;
        }
        let start = i;
        if matches!(b, b'+' | b'-') {
            i += 1;
        }
        let mut saw_digit = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            saw_digit = true;
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                saw_digit = true;
                i += 1;
            }
        }
        if saw_digit && i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
            let exp_start = i;
            i += 1;
            if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                i += 1;
            }
            let digits = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i == digits {
                i = exp_start;
            }
        }
        if !saw_digit {
            i = start + 1;
            continue;
        }
        if let Ok(v) = d[start..i].parse::<f64>() {
            out.push(SvgToken::Num(v));
        }
    }
    out
}

fn svg_pos(rect: Rect, x: f64, y: f64) -> Pos2 {
    Pos2::new(
        rect.left() + rect.width() * (x as f32 / 24.0),
        rect.top() + rect.height() * (y as f32 / 24.0),
    )
}

fn push_cubic(
    out: &mut Vec<Pos2>,
    rect: Rect,
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
) {
    for step in 1..=12 {
        let t = step as f64 / 12.0;
        let mt = 1.0 - t;
        let x = mt * mt * mt * p0.0
            + 3.0 * mt * mt * t * p1.0
            + 3.0 * mt * t * t * p2.0
            + t * t * t * p3.0;
        let y = mt * mt * mt * p0.1
            + 3.0 * mt * mt * t * p1.1
            + 3.0 * mt * t * t * p2.1
            + t * t * t * p3.1;
        out.push(svg_pos(rect, x, y));
    }
}

fn push_quadratic(out: &mut Vec<Pos2>, rect: Rect, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) {
    for step in 1..=10 {
        let t = step as f64 / 10.0;
        let mt = 1.0 - t;
        let x = mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0;
        let y = mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1;
        out.push(svg_pos(rect, x, y));
    }
}

fn angle_between(ux: f64, uy: f64, vx: f64, vy: f64) -> f64 {
    let dot = ux * vx + uy * vy;
    let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy))
        .sqrt()
        .max(1e-18);
    let sign = if ux * vy - uy * vx < 0.0 { -1.0 } else { 1.0 };
    sign * (dot / len).clamp(-1.0, 1.0).acos()
}

#[allow(clippy::too_many_arguments)]
fn push_svg_arc(
    out: &mut Vec<Pos2>,
    rect: Rect,
    from: (f64, f64),
    mut rx: f64,
    mut ry: f64,
    rotation_deg: f64,
    large_arc: bool,
    sweep: bool,
    to: (f64, f64),
) {
    if rx.abs() < 1e-12
        || ry.abs() < 1e-12
        || (from.0 - to.0).abs() < 1e-12 && (from.1 - to.1).abs() < 1e-12
    {
        out.push(svg_pos(rect, to.0, to.1));
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    let phi = rotation_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx = (from.0 - to.0) * 0.5;
    let dy = (from.1 - to.1) * 0.5;
    let x1p = cos_phi * dx + sin_phi * dy;
    let y1p = -sin_phi * dx + cos_phi * dy;
    let radii_check = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
    if radii_check > 1.0 {
        let scale = radii_check.sqrt();
        rx *= scale;
        ry *= scale;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p).max(0.0);
    let den = (rx * rx * y1p * y1p + ry * ry * x1p * x1p).max(1e-18);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cos_phi * cxp - sin_phi * cyp + (from.0 + to.0) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (from.1 + to.1) * 0.5;
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let start = angle_between(1.0, 0.0, ux, uy);
    let mut delta = angle_between(ux, uy, vx, vy);
    if !sweep && delta > 0.0 {
        delta -= TAU as f64;
    } else if sweep && delta < 0.0 {
        delta += TAU as f64;
    }
    let steps = ((delta.abs() / (TAU as f64 / 24.0)).ceil() as usize).clamp(4, 32);
    for step in 1..=steps {
        let a = start + delta * (step as f64 / steps as f64);
        let x = cx + rx * a.cos() * cos_phi - ry * a.sin() * sin_phi;
        let y = cy + rx * a.cos() * sin_phi + ry * a.sin() * cos_phi;
        out.push(svg_pos(rect, x, y));
    }
}

fn parse_svg_strokes(rect: Rect, d: &str) -> Vec<(Vec<Pos2>, bool)> {
    use SvgToken::{Cmd, Num};
    let tokens = tokenize_svg_path(d);
    let mut paths: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut pts: Vec<Pos2> = Vec::new();
    let mut i = 0usize;
    let mut cmd = '\0';
    let mut cur = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    let mut last_q_ctrl: Option<(f64, f64)> = None;

    macro_rules! num {
        () => {{
            let v = match tokens.get(i) {
                Some(Num(v)) => *v,
                _ => break,
            };
            i += 1;
            v
        }};
    }
    macro_rules! has_num {
        () => {
            matches!(tokens.get(i), Some(Num(_)))
        };
    }

    while i < tokens.len() {
        if let Some(Cmd(c)) = tokens.get(i) {
            cmd = *c;
            i += 1;
        } else if cmd == 'M' {
            cmd = 'L';
        } else if cmd == 'm' {
            cmd = 'l';
        }
        let rel = cmd.is_ascii_lowercase();
        match cmd.to_ascii_uppercase() {
            'M' => {
                let mut first = true;
                while has_num!() {
                    let mut x = num!();
                    let mut y = num!();
                    if rel {
                        x += cur.0;
                        y += cur.1;
                    }
                    if first {
                        if !pts.is_empty() {
                            paths.push((std::mem::take(&mut pts), false));
                        }
                        cur = (x, y);
                        start = cur;
                        pts.push(svg_pos(rect, x, y));
                        first = false;
                    } else {
                        cur = (x, y);
                        pts.push(svg_pos(rect, x, y));
                    }
                    last_q_ctrl = None;
                }
            }
            'L' => {
                while has_num!() {
                    let mut x = num!();
                    let mut y = num!();
                    if rel {
                        x += cur.0;
                        y += cur.1;
                    }
                    cur = (x, y);
                    pts.push(svg_pos(rect, x, y));
                    last_q_ctrl = None;
                }
            }
            'H' => {
                while has_num!() {
                    let mut x = num!();
                    if rel {
                        x += cur.0;
                    }
                    cur = (x, cur.1);
                    pts.push(svg_pos(rect, cur.0, cur.1));
                    last_q_ctrl = None;
                }
            }
            'V' => {
                while has_num!() {
                    let mut y = num!();
                    if rel {
                        y += cur.1;
                    }
                    cur = (cur.0, y);
                    pts.push(svg_pos(rect, cur.0, cur.1));
                    last_q_ctrl = None;
                }
            }
            'C' => {
                while has_num!() {
                    let mut x1 = num!();
                    let mut y1 = num!();
                    let mut x2 = num!();
                    let mut y2 = num!();
                    let mut x = num!();
                    let mut y = num!();
                    if rel {
                        x1 += cur.0;
                        y1 += cur.1;
                        x2 += cur.0;
                        y2 += cur.1;
                        x += cur.0;
                        y += cur.1;
                    }
                    let p0 = cur;
                    cur = (x, y);
                    push_cubic(&mut pts, rect, p0, (x1, y1), (x2, y2), cur);
                    last_q_ctrl = None;
                }
            }
            'Q' => {
                while has_num!() {
                    let mut x1 = num!();
                    let mut y1 = num!();
                    let mut x = num!();
                    let mut y = num!();
                    if rel {
                        x1 += cur.0;
                        y1 += cur.1;
                        x += cur.0;
                        y += cur.1;
                    }
                    let p0 = cur;
                    cur = (x, y);
                    push_quadratic(&mut pts, rect, p0, (x1, y1), cur);
                    last_q_ctrl = Some((x1, y1));
                }
            }
            'T' => {
                while has_num!() {
                    let mut x = num!();
                    let mut y = num!();
                    if rel {
                        x += cur.0;
                        y += cur.1;
                    }
                    let ctrl =
                        last_q_ctrl.map_or(cur, |(cx, cy)| (2.0 * cur.0 - cx, 2.0 * cur.1 - cy));
                    let p0 = cur;
                    cur = (x, y);
                    push_quadratic(&mut pts, rect, p0, ctrl, cur);
                    last_q_ctrl = Some(ctrl);
                }
            }
            'A' => {
                while has_num!() {
                    let rx = num!();
                    let ry = num!();
                    let rot = num!();
                    let large = num!() != 0.0;
                    let sweep = num!() != 0.0;
                    let mut x = num!();
                    let mut y = num!();
                    if rel {
                        x += cur.0;
                        y += cur.1;
                    }
                    let p0 = cur;
                    cur = (x, y);
                    push_svg_arc(&mut pts, rect, p0, rx, ry, rot, large, sweep, cur);
                    last_q_ctrl = None;
                }
            }
            'Z' => {
                cur = start;
                if !pts.is_empty() {
                    paths.push((std::mem::take(&mut pts), true));
                }
                last_q_ctrl = None;
            }
            _ => {
                i = tokens.len();
            }
        }
    }
    if !pts.is_empty() {
        paths.push((pts, false));
    }
    paths
}

fn paint_svg_stroke_icon(painter: &Painter, rect: Rect, path: &str, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let width = (side * (1.6 / 24.0)).clamp(1.0, 2.2);
    let stroke = Stroke::new(width, color);
    for (points, closed) in parse_svg_strokes(rect, path) {
        if points.len() < 2 {
            continue;
        }
        if closed {
            painter.add(Shape::closed_line(points, stroke));
        } else {
            painter.add(Shape::line(points, stroke));
        }
    }
}

/// Paints a crisp procedural CM3 vector icon inside `rect` using `color`.
pub fn paint_cm3_icon(painter: &Painter, rect: Rect, icon: Cm3Icon, color: Color32) {
    if let Some(path) = svg_icon_path(icon) {
        paint_svg_stroke_icon(painter, rect, path, color);
        return;
    }
    let side = rect.width().min(rect.height()).max(1.0);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let sw = (side * 0.085).clamp(1.2, 2.4);
    let stroke = Stroke::new(sw, color);
    let thin = Stroke::new((side * 0.065).clamp(1.0, 1.8), color);

    match icon {
        Cm3Icon::New => {
            // Crisp thin 8-spoked asterisk / starburst (21x21 at 25px)
            let c = r.center();
            let half_len = side * 0.39;
            let half_thick = side * 0.052;
            for i in 0..4 {
                paint_rotated_rect(
                    painter,
                    c,
                    (i as f32) * FRAC_PI_4,
                    half_len,
                    half_thick,
                    color,
                );
            }
        }
        Cm3Icon::Load => {
            // Solid filled flat closed folder (21x19 at 25px)
            paint_solid_folder(painter, r, 0.10, 0.90, 0.14, 0.86, color);
        }
        Cm3Icon::Save => {
            // Solid downward arrow over a single flat horizontal bottom bar (head y=21..26 at 25px)
            let shaft = Rect::from_min_max(pt(r, 0.44, 0.10), pt(r, 0.56, 0.58));
            painter.rect_filled(shaft, CornerRadius::ZERO, color);
            let head = vec![pt(r, 0.50, 0.78), pt(r, 0.24, 0.54), pt(r, 0.76, 0.54)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
            let tray_bottom = Rect::from_min_max(pt(r, 0.14, 0.78), pt(r, 0.86, 0.90));
            painter.rect_filled(tray_bottom, CornerRadius::ZERO, color);
        }
        Cm3Icon::Undo => {
            // Thick solid curved swooping arrow pointing left
            paint_swoop_arrow(painter, r, false, color);
        }
        Cm3Icon::Redo => {
            // Thick solid curved swooping arrow pointing right
            paint_swoop_arrow(painter, r, true, color);
        }
        Cm3Icon::Menu => {
            // 3 unfeathered crisp 2px full-width horizontal bars at y = +6, +14.5, +24 (at 30px)
            let bar_h = (side * (2.0 / 30.0)).round().max(1.0);
            let x0 = r.left().round();
            let x1 = r.right().round().max(x0 + 1.0);
            let mut mesh = Mesh::default();
            for (frac, snap_y) in [
                (6.0_f32 / 30.0, true),
                (14.5 / 30.0, false),
                (24.0 / 30.0, true),
            ] {
                let raw_y = r.top() + side * frac;
                let y0 = if snap_y {
                    raw_y.round()
                } else {
                    (raw_y * 2.0).round() * 0.5
                };
                push_crisp_quad(
                    &mut mesh,
                    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y0 + bar_h)),
                    color,
                );
            }
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::Project => {
            // Solid filled closed folder (30x24 at 30px, tab top-left)
            paint_solid_folder(painter, r, 0.01, 0.99, 0.10, 0.90, color);
        }
        Cm3Icon::Sequence => {
            // Two crisp 2px vertical end-bars framing 3 staggered 3px horizontal clip bars
            let mut mesh = Mesh::default();
            let bar_w = (side * (2.0 / 30.0)).round().max(1.0);
            let clip_h = (side * (3.0 / 30.0)).round().max(1.0);
            let y_top = (r.top() + side * (7.0 / 30.0)).round();
            let y_bot = (r.top() + side * (23.0 / 30.0)).round();
            let lx = r.left().round();
            let rx = (r.right() - bar_w).round();
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(lx, y_top), Pos2::new(lx + bar_w, y_bot)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(rx, y_top), Pos2::new(rx + bar_w, y_bot)),
                color,
            );
            for (x0, x1, y_frac) in [
                (0.10_f32, 0.40_f32, 9.0_f32 / 30.0),
                (0.17, 0.63, 13.5 / 30.0),
                (0.47, 0.83, 18.0 / 30.0),
            ] {
                let cx0 = (r.left() + side * x0).round();
                let cx1 = (r.left() + side * x1).round().max(cx0 + 1.0);
                let cy0 = (r.top() + side * y_frac).round();
                push_crisp_quad(
                    &mut mesh,
                    Rect::from_min_max(Pos2::new(cx0, cy0), Pos2::new(cx1, cy0 + clip_h)),
                    color,
                );
            }
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::Edit2 => {
            // Solid filled diagonal pencil tilted 45° (22x22 at 30px)
            let dp = |s: f32, w: f32| pt(r, 0.15 + s + w, 0.83 - s + w);
            let hw = 0.095;
            let tip = vec![dp(0.0, 0.0), dp(0.18, -hw), dp(0.18, hw)];
            painter.add(Shape::convex_polygon(tip, color, Stroke::NONE));
            let shaft = vec![dp(0.17, -hw), dp(0.64, -hw), dp(0.64, hw), dp(0.17, hw)];
            painter.add(Shape::convex_polygon(shaft, color, Stroke::NONE));
        }
        Cm3Icon::Objects => {
            // Oblique wireframe 3D cube (28x26 at 30px; thicker edges at Media card size)
            let stroke_w = if side <= 34.0 {
                (side * 0.058).clamp(1.2, 1.8)
            } else {
                (side * 0.068).clamp(2.2, 3.6)
            };
            let cube_stroke = Stroke::new(stroke_w, color);
            let back = Rect::from_min_max(pt(r, 0.08, 0.10), pt(r, 0.65, 0.65));
            let front = Rect::from_min_max(pt(r, 0.35, 0.36), pt(r, 0.92, 0.90));
            painter.rect_stroke(back, CornerRadius::ZERO, cube_stroke, StrokeKind::Middle);
            painter.rect_stroke(front, CornerRadius::ZERO, cube_stroke, StrokeKind::Middle);
            painter.line_segment([back.left_top(), front.left_top()], cube_stroke);
            painter.line_segment([back.right_top(), front.right_top()], cube_stroke);
            painter.line_segment([back.left_bottom(), front.left_bottom()], cube_stroke);
            painter.line_segment([back.right_bottom(), front.right_bottom()], cube_stroke);
        }
        Cm3Icon::Fx => {
            // Solid filled 9-pointed irregular starburst polygon with narrower spikes & compact core
            let c = r.center();
            const SPIKES: usize = 9;
            // (angle_deg, outer_radius_frac, inner_radius_frac)
            let spec: [(f32, f32, f32); SPIKES] = [
                (-96.0, 0.47, 0.22),
                (-66.0, 0.43, 0.21),
                (-12.0, 0.48, 0.23),
                (25.0, 0.48, 0.22),
                (65.0, 0.43, 0.21),
                (96.0, 0.48, 0.22),
                (142.0, 0.44, 0.21),
                (176.0, 0.49, 0.23),
                (212.0, 0.47, 0.22),
            ];
            let polar = |deg: f32, rad_frac: f32| {
                let a = deg.to_radians();
                Pos2::new(
                    c.x + a.cos() * side * rad_frac,
                    c.y + a.sin() * side * rad_frac,
                )
            };
            painter.circle_filled(c, side * 0.22, color);
            for i in 0..SPIKES {
                let (deg_cur, r_out, r_in_cur) = spec[i];
                let (deg_prev, _, r_in_prev) = spec[(i + SPIKES - 1) % SPIKES];
                let (deg_next, _, _) = spec[(i + 1) % SPIKES];
                let mid_prev = {
                    let mut d = deg_cur - deg_prev;
                    if d < 0.0 {
                        d += 360.0;
                    }
                    deg_cur - d * 0.5 - 1.0
                };
                let mid_next = {
                    let mut d = deg_next - deg_cur;
                    if d < 0.0 {
                        d += 360.0;
                    }
                    deg_cur + d * 0.5 + 1.0
                };
                let kite = vec![
                    c,
                    polar(mid_prev, r_in_prev),
                    polar(deg_cur, r_out),
                    polar(mid_next, r_in_cur),
                ];
                painter.add(Shape::convex_polygon(kite, color, Stroke::NONE));
            }
        }
        Cm3Icon::Export => {
            // Wide tall U-tray (4px arms & bottom at 30px) + narrow upward arrow above it
            let shaft = Rect::from_min_max(pt(r, 0.44, 0.28), pt(r, 0.56, 0.63));
            painter.rect_filled(shaft, CornerRadius::ZERO, color);
            let head = vec![pt(r, 0.50, 0.08), pt(r, 0.67, 0.30), pt(r, 0.33, 0.30)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
            let tray_bottom = Rect::from_min_max(pt(r, 0.07, 0.85), pt(r, 0.93, 0.96));
            let tray_left = Rect::from_min_max(pt(r, 0.07, 0.38), pt(r, 0.18, 0.96));
            let tray_right = Rect::from_min_max(pt(r, 0.82, 0.38), pt(r, 0.93, 0.96));
            painter.rect_filled(tray_bottom, CornerRadius::ZERO, color);
            painter.rect_filled(tray_left, CornerRadius::ZERO, color);
            painter.rect_filled(tray_right, CornerRadius::ZERO, color);
        }
        Cm3Icon::TabRestore => {
            // Clockwise circular restore arrow with top right-pointing triangular head (25x29 at 30px)
            let c = pt(r, 0.51, 0.52);
            let rad = side * 0.35;
            let arc_stroke = Stroke::new((side * 0.135).clamp(1.8, 4.0), color);
            let start_deg = -22.0_f32;
            let end_deg = 268.0_f32;
            const SEGS: usize = 24;
            let mut pts = Vec::with_capacity(SEGS + 1);
            for i in 0..=SEGS {
                let u = i as f32 / SEGS as f32;
                let ang = (start_deg + (end_deg - start_deg) * u).to_radians();
                pts.push(Pos2::new(c.x + ang.cos() * rad, c.y + ang.sin() * rad));
            }
            painter.add(Shape::line(pts, arc_stroke));
            let head = vec![pt(r, 0.73, 0.18), pt(r, 0.50, 0.01), pt(r, 0.50, 0.34)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        Cm3Icon::About => {
            // Uncircled bold serif 'i' with detached round dot (12x29 at 30px)
            painter.circle_filled(pt(r, 0.50, 0.13), side * 0.09, color);
            let mut mesh = Mesh::default();
            let snap_box = |x0: f32, y0: f32, x1: f32, y1: f32| {
                Rect::from_min_max(
                    Pos2::new(
                        (r.left() + side * x0).round(),
                        (r.top() + side * y0).round(),
                    ),
                    Pos2::new(
                        (r.left() + side * x1).round(),
                        (r.top() + side * y1).round(),
                    ),
                )
            };
            push_crisp_quad(&mut mesh, snap_box(0.41, 0.30, 0.59, 0.93), color);
            push_crisp_quad(&mut mesh, snap_box(0.31, 0.30, 0.59, 0.40), color);
            push_crisp_quad(&mut mesh, snap_box(0.31, 0.86, 0.69, 0.96), color);
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::Plugins => {
            // Solid tilted +45° diamond jigsaw piece (28x28 at 30px):
            // corners at N/S/E/W, protruding round knobs on NW (-u) & SE (+u), notches on NE (-v) & SW (+v)
            let c = r.center();
            let (sin, cos) = FRAC_PI_4.sin_cos();
            let u_vec = Vec2::new(cos, sin);
            let v_vec = Vec2::new(-sin, cos);
            let lp = |u: f32, v: f32| c + u_vec * (u * side) + v_vec * (v * side);
            let local_rect = |u0: f32, v0: f32, u1: f32, v1: f32| {
                painter.add(Shape::convex_polygon(
                    vec![lp(u0, v0), lp(u1, v0), lp(u1, v1), lp(u0, v1)],
                    color,
                    Stroke::NONE,
                ));
            };
            let h = 0.33_f32;
            let n = 0.08_f32;
            let d = 0.12_f32;
            let ov = 0.01_f32;
            // -u wing, center bridge between NE/SW notches, and +u wing
            local_rect(-h, -h, -n, h);
            local_rect(-n - ov, -h + d, n + ov, h - d);
            local_rect(n, -h, h, h);
            // Protruding round knobs on NW (-u) and SE (+u) edges
            local_rect(-h - 0.07, -0.055, -h + ov, 0.055);
            painter.circle_filled(lp(-h - 0.10, 0.0), side * 0.105, color);
            local_rect(h - ov, -0.055, h + 0.07, 0.055);
            painter.circle_filled(lp(h + 0.10, 0.0), side * 0.105, color);
        }
        Cm3Icon::TabAssets => {
            // Crisp unfeathered integer-snapped 4x4 grid-library icon (23..24px with uniform 5px tiles & 1px gaps at 30px)
            const N: usize = 4;
            let step = (side * 0.20).round().max(2.0);
            let gap = (side / 30.0).round().max(1.0);
            let tile_px = (step - gap).max(1.0);
            let grid_span = (N as f32) * step - gap;
            let ox = (r.left() + (side - grid_span) * 0.5).floor();
            let oy = (r.top() + (side - grid_span) * 0.5).floor();
            let mut mesh = Mesh::default();
            for row in 0..N {
                for col in 0..N {
                    let x0 = ox + (col as f32) * step;
                    let y0 = oy + (row as f32) * step;
                    push_crisp_quad(
                        &mut mesh,
                        Rect::from_min_size(Pos2::new(x0, y0), Vec2::splat(tile_px)),
                        color,
                    );
                }
            }
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::Settings => {
            // Solid 6-tooth gear (24x24 at 30px): flat top & bottom teeth at 30°+60°k clearly
            // protruding beyond the gear ring. Note: epaint's `circle_stroke` strokes OUTSIDE
            // `radius`, so `radius = 0.135*side` (inner hole ~8px dia) + `width = 0.185*side`
            // produces an outer ring radius of `0.32*side` (~19px dia), leaving the `0.405*side`
            // (~24px dia) teeth boldly protruding with crisp notches between them.
            let c = Pos2::new(
                r.center().x - side * (0.5 / 30.0),
                r.center().y - side * (0.5 / 30.0),
            );
            painter.circle_stroke(c, side * 0.135, Stroke::new(side * 0.185, color));
            let r0 = side * 0.27;
            let r1 = side * 0.405;
            let hw_base = side * 0.14;
            let hw_tip = side * 0.098;
            for i in 0..6 {
                let ang = (i as f32) * (TAU / 6.0) + TAU / 12.0;
                let (sin, cos) = ang.sin_cos();
                let dir = Vec2::new(cos, sin);
                let perp = Vec2::new(-sin, cos);
                let tooth = vec![
                    c + dir * r0 - perp * hw_base,
                    c + dir * r1 - perp * hw_tip,
                    c + dir * r1 + perp * hw_tip,
                    c + dir * r0 + perp * hw_base,
                ];
                painter.add(Shape::convex_polygon(tooth, color, Stroke::NONE));
            }
        }
        Cm3Icon::Camera => {
            // Iconic 2-reel movie camera silhouette (19x17 at 25px): larger left reel + smaller right reel
            let body = Rect::from_min_max(pt(r, 0.14, 0.44), pt(r, 0.68, 0.84));
            painter.rect_filled(body, CornerRadius::ZERO, color);
            painter.circle_filled(pt(r, 0.26, 0.26), side * 0.135, color);
            painter.circle_filled(pt(r, 0.51, 0.31), side * 0.105, color);
            let lens = vec![
                pt(r, 0.66, 0.56),
                pt(r, 0.88, 0.44),
                pt(r, 0.88, 0.84),
                pt(r, 0.66, 0.72),
            ];
            painter.add(Shape::convex_polygon(lens, color, Stroke::NONE));
        }
        Cm3Icon::Transform => {
            // 2D bounding box with crisp 1px unfeathered connecting edges & 4x4 corner handles
            let x0 = (r.left() + side * 0.22).round();
            let x1 = (r.left() + side * 0.78).round();
            let y0 = (r.top() + side * 0.22).round();
            let y1 = (r.top() + side * 0.78).round();
            let mut mesh = Mesh::default();
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1 + 1.0, y0 + 1.0)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(x0, y1), Pos2::new(x1 + 1.0, y1 + 1.0)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x0 + 1.0, y1 + 1.0)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(x1, y0), Pos2::new(x1 + 1.0, y1 + 1.0)),
                color,
            );
            let hs = (side * 0.16).round().max(3.0);
            let half = (hs * 0.5).floor();
            for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                push_crisp_quad(
                    &mut mesh,
                    Rect::from_min_size(Pos2::new(cx - half, cy - half), Vec2::splat(hs)),
                    color,
                );
            }
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::TransparencyGrid => {
            // Crisp integer-snapped 4x4 checkerboard square (16x16 at 25px, shifted +3px Y to match Zoidium)
            const N: usize = 4;
            let cell = (side * 0.16).round().max(1.0);
            let grid_size = cell * (N as f32);
            let gx = (r.center().x - grid_size * 0.5).round();
            let gy = (r.center().y - grid_size * 0.5 + side * 0.10).round();
            let mut mesh = Mesh::default();
            for row in 0..N {
                for col in 0..N {
                    if (row + col) % 2 == 0 {
                        let x0 = gx + (col as f32) * cell;
                        let y0 = gy + (row as f32) * cell;
                        push_crisp_quad(
                            &mut mesh,
                            Rect::from_min_size(Pos2::new(x0, y0), Vec2::splat(cell)),
                            color,
                        );
                    }
                }
            }
            // Crisp 1px outer frame around the 16x16 grid
            let gx1 = gx + grid_size;
            let gy1 = gy + grid_size;
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(gx, gy), Pos2::new(gx1, gy + 1.0)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(gx, gy1 - 1.0), Pos2::new(gx1, gy1)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(gx, gy + 1.0), Pos2::new(gx + 1.0, gy1 - 1.0)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_max(Pos2::new(gx1 - 1.0, gy + 1.0), Pos2::new(gx1, gy1 - 1.0)),
                color,
            );
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::Start => {
            // Jump to start (|<): 17x17 inside 25px box
            let bar = Rect::from_min_max(pt(r, 0.18, 0.19), pt(r, 0.32, 0.81));
            painter.rect_filled(bar, CornerRadius::ZERO, color);
            let tri = vec![pt(r, 0.32, 0.50), pt(r, 0.82, 0.19), pt(r, 0.82, 0.81)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Cm3Icon::PrevFrame => {
            // Step back one frame (<|): 17x17 inside 25px box
            let tri = vec![pt(r, 0.18, 0.50), pt(r, 0.64, 0.19), pt(r, 0.64, 0.81)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
            let bar = Rect::from_min_max(pt(r, 0.70, 0.19), pt(r, 0.84, 0.81));
            painter.rect_filled(bar, CornerRadius::ZERO, color);
        }
        Cm3Icon::Play => {
            let tri = vec![pt(r, 0.14, 0.14), pt(r, 0.86, 0.50), pt(r, 0.14, 0.86)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Cm3Icon::Pause => {
            // Two crisp 5px bars with a 5px inner gap (15x17 at 25px)
            let left = Rect::from_min_max(pt(r, 0.20, 0.18), pt(r, 0.40, 0.82));
            let right = Rect::from_min_max(pt(r, 0.60, 0.18), pt(r, 0.80, 0.82));
            painter.rect_filled(left, CornerRadius::ZERO, color);
            painter.rect_filled(right, CornerRadius::ZERO, color);
        }
        Cm3Icon::NextFrame => {
            // Step forward one frame (|>): 17x17 inside 25px box
            let bar = Rect::from_min_max(pt(r, 0.16, 0.19), pt(r, 0.30, 0.81));
            painter.rect_filled(bar, CornerRadius::ZERO, color);
            let tri = vec![pt(r, 0.36, 0.19), pt(r, 0.82, 0.50), pt(r, 0.36, 0.81)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Cm3Icon::End => {
            // Jump to end (>|): 17x17 inside 25px box
            let tri = vec![pt(r, 0.18, 0.19), pt(r, 0.68, 0.50), pt(r, 0.18, 0.81)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
            let bar = Rect::from_min_max(pt(r, 0.68, 0.19), pt(r, 0.82, 0.81));
            painter.rect_filled(bar, CornerRadius::ZERO, color);
        }
        Cm3Icon::Loop => {
            // Two opposing thicker rounded repeat arrows
            let loop_stroke = Stroke::new((side * 0.105).clamp(1.8, 2.8), color);
            let top = vec![
                pt(r, 0.10, 0.72),
                pt(r, 0.10, 0.38),
                pt(r, 0.13, 0.31),
                pt(r, 0.20, 0.28),
                pt(r, 0.60, 0.28),
            ];
            painter.add(Shape::line(top, loop_stroke));
            let top_head = vec![pt(r, 0.76, 0.28), pt(r, 0.56, 0.14), pt(r, 0.56, 0.42)];
            painter.add(Shape::convex_polygon(top_head, color, Stroke::NONE));

            let bot = vec![
                pt(r, 0.90, 0.28),
                pt(r, 0.90, 0.62),
                pt(r, 0.87, 0.69),
                pt(r, 0.80, 0.72),
                pt(r, 0.40, 0.72),
            ];
            painter.add(Shape::line(bot, loop_stroke));
            let bot_head = vec![pt(r, 0.24, 0.72), pt(r, 0.44, 0.58), pt(r, 0.44, 0.86)];
            painter.add(Shape::convex_polygon(bot_head, color, Stroke::NONE));
        }
        Cm3Icon::Graph => {
            // Smooth upward parabolic bell arch + compact baseline endpoints (y=534..548 at 25px)
            const SAMPLES: usize = 16;
            let mut curve = Vec::with_capacity(SAMPLES + 1);
            for i in 0..=SAMPLES {
                let u = i as f32 / SAMPLES as f32;
                let arch = 4.0 * u * (1.0 - u);
                curve.push(pt(r, 0.14 + u * 0.72, 0.74 - arch * 0.52));
            }
            painter.add(Shape::line(curve, thin));
            painter.circle_filled(pt(r, 0.14, 0.74), side * 0.045, color);
            painter.circle_filled(pt(r, 0.86, 0.74), side * 0.045, color);
        }
        Cm3Icon::InterpBezier => {
            // S-curve with two tangent handles (CM3 interp_1 icon)
            let mut curve = Vec::with_capacity(13);
            for i in 0..=12 {
                let u = i as f32 / 12.0;
                let y = 3.0 * u * u - 2.0 * u * u * u;
                curve.push(pt(r, 0.14 + u * 0.72, 0.82 - y * 0.64));
            }
            painter.add(Shape::line(curve, stroke));
            painter.line_segment([pt(r, 0.14, 0.82), pt(r, 0.46, 0.82)], thin);
            painter.line_segment([pt(r, 0.86, 0.18), pt(r, 0.54, 0.18)], thin);
            painter.circle_filled(pt(r, 0.46, 0.82), side * 0.06, color);
            painter.circle_filled(pt(r, 0.54, 0.18), side * 0.06, color);
        }
        Cm3Icon::InterpStandard => {
            // Standard easing curve (CM3 interp_0 icon)
            let mut curve = Vec::with_capacity(13);
            for i in 0..=12 {
                let u = i as f32 / 12.0;
                let y = u * u;
                curve.push(pt(r, 0.14 + u * 0.72, 0.82 - y * 0.64));
            }
            painter.add(Shape::line(curve, stroke));
            painter.circle_filled(pt(r, 0.14, 0.82), side * 0.06, color);
            painter.circle_filled(pt(r, 0.86, 0.18), side * 0.06, color);
        }
        Cm3Icon::Stopwatch => {
            // Solid top crown button + angled pusher at ~1:30 + thick hollow ring
            // (epaint circle_stroke strokes OUTSIDE `radius`, so inner_rad = outer - watch_w)
            let c = pt(r, 0.50, 0.61);
            let watch_w = (side * 0.11).clamp(1.6, 2.2);
            let inner_rad = (side * 0.35 - watch_w).max(side * 0.18);
            let watch_stroke = Stroke::new(watch_w, color);
            painter.circle_stroke(c, inner_rad, watch_stroke);
            let crown = Rect::from_min_max(pt(r, 0.38, 0.06), pt(r, 0.62, 0.24));
            painter.rect_filled(crown, CornerRadius::ZERO, color);
            let pusher_ang = (-42.0_f32).to_radians();
            let dir = Vec2::new(pusher_ang.cos(), pusher_ang.sin());
            painter.line_segment(
                [
                    c + dir * (inner_rad + watch_w * 0.5),
                    c + dir * (inner_rad + watch_w + side * 0.11),
                ],
                watch_stroke,
            );
        }
        Cm3Icon::KeyframeHollow => {
            let kf_stroke = Stroke::new((side * 0.11).clamp(1.6, 2.2), color);
            let diamond = vec![
                pt(r, 0.50, 0.12),
                pt(r, 0.88, 0.50),
                pt(r, 0.50, 0.88),
                pt(r, 0.12, 0.50),
            ];
            painter.add(Shape::closed_line(diamond, kf_stroke));
        }
        Cm3Icon::KeyframeSolid => {
            let diamond = vec![
                pt(r, 0.50, 0.14),
                pt(r, 0.86, 0.50),
                pt(r, 0.50, 0.86),
                pt(r, 0.14, 0.50),
            ];
            painter.add(Shape::convex_polygon(diamond, color, Stroke::NONE));
        }
        Cm3Icon::PrevKf => {
            let tri = vec![pt(r, 0.24, 0.50), pt(r, 0.72, 0.12), pt(r, 0.72, 0.88)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Cm3Icon::NextKf => {
            let tri = vec![pt(r, 0.76, 0.50), pt(r, 0.28, 0.12), pt(r, 0.28, 0.88)];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Cm3Icon::Add => {
            // Crisp unfeathered solid + glyph (15x15 with 3px arms at 20px, 2px arms at 15px)
            let thick = if side >= 18.0 { 3.0 } else { 2.0 };
            let span = if side >= 18.0 {
                (side * 0.75).round()
            } else {
                (side * 0.86).round()
            }
            .max(thick);
            let cx = r.center().x.round();
            let cy = r.center().y.round();
            let half_span = (span * 0.5).floor();
            let half_t = (thick * 0.5).floor();
            let x0 = cx - half_span;
            let y0 = cy - half_span;
            let mut mesh = Mesh::default();
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_size(Pos2::new(cx - half_t, y0), Vec2::new(thick, span)),
                color,
            );
            push_crisp_quad(
                &mut mesh,
                Rect::from_min_size(Pos2::new(x0, cy - half_t), Vec2::new(span, thick)),
                color,
            );
            painter.add(Shape::mesh(mesh));
        }
        Cm3Icon::Duplicate => {
            let back = Rect::from_min_max(pt(r, 0.32, 0.14), pt(r, 0.84, 0.66));
            painter.rect_stroke(back, CornerRadius::ZERO, thin, StrokeKind::Inside);
            let front = Rect::from_min_max(pt(r, 0.16, 0.34), pt(r, 0.68, 0.86));
            painter.rect_filled(front, CornerRadius::ZERO, color);
        }
        Cm3Icon::Copy => {
            let back = Rect::from_min_max(pt(r, 0.34, 0.14), pt(r, 0.84, 0.64));
            painter.rect_stroke(back, CornerRadius::ZERO, thin, StrokeKind::Inside);
            let front = Rect::from_min_max(pt(r, 0.16, 0.34), pt(r, 0.66, 0.86));
            painter.rect_filled(front, CornerRadius::ZERO, color);
            painter.rect_stroke(front, CornerRadius::ZERO, thin, StrokeKind::Inside);
        }
        Cm3Icon::Paste => {
            let board = Rect::from_min_max(pt(r, 0.20, 0.18), pt(r, 0.80, 0.88));
            painter.rect_stroke(board, CornerRadius::same(1), thin, StrokeKind::Inside);
            let clip = Rect::from_min_max(pt(r, 0.36, 0.10), pt(r, 0.64, 0.28));
            painter.rect_filled(clip, CornerRadius::same(1), color);
            painter.line_segment([pt(r, 0.32, 0.48), pt(r, 0.68, 0.48)], thin);
            painter.line_segment([pt(r, 0.32, 0.64), pt(r, 0.68, 0.64)], thin);
        }
        Cm3Icon::Remove => {
            // Crisp X cross matching Zoidium's delete glyph
            let x_stroke = Stroke::new((side * 0.13).clamp(1.6, 2.2), color);
            painter.line_segment([pt(r, 0.18, 0.18), pt(r, 0.82, 0.82)], x_stroke);
            painter.line_segment([pt(r, 0.82, 0.18), pt(r, 0.18, 0.82)], x_stroke);
        }
        Cm3Icon::Reset => {
            // Tall clockwise circular reload arrow with top right-pointing triangular head
            // (matches Zoidium L1_reset 19x23 at 25px and Sequence/Edit Reset 15x17 at 20px)
            let c = pt(r, 0.50, 0.57);
            let rad = side * 0.31;
            let arc_stroke = Stroke::new((side * 0.12).clamp(1.8, 3.0), color);
            let start_deg = -22.0_f32;
            let end_deg = 268.0_f32;
            const SEGS: usize = 20;
            let mut pts = Vec::with_capacity(SEGS + 1);
            for i in 0..=SEGS {
                let u = i as f32 / SEGS as f32;
                let ang = (start_deg + (end_deg - start_deg) * u).to_radians();
                pts.push(Pos2::new(c.x + ang.cos() * rad, c.y + ang.sin() * rad));
            }
            painter.add(Shape::line(pts, arc_stroke));
            let head = vec![pt(r, 0.72, 0.24), pt(r, 0.49, 0.08), pt(r, 0.49, 0.40)];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        Cm3Icon::Code => {
            // Angle brackets < / >
            painter.add(Shape::line(
                vec![pt(r, 0.36, 0.26), pt(r, 0.14, 0.50), pt(r, 0.36, 0.74)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![pt(r, 0.64, 0.26), pt(r, 0.86, 0.50), pt(r, 0.64, 0.74)],
                stroke,
            ));
            painter.line_segment([pt(r, 0.56, 0.22), pt(r, 0.44, 0.78)], thin);
        }
        Cm3Icon::Eyedropper => {
            // Thick diagonal pipette matching Zoidium swatch eyedropper
            let barrel_stroke = Stroke::new((side * 0.15).clamp(1.8, 2.6), color);
            painter.line_segment([pt(r, 0.20, 0.80), pt(r, 0.66, 0.34)], barrel_stroke);
            painter.line_segment([pt(r, 0.48, 0.22), pt(r, 0.76, 0.50)], barrel_stroke);
            painter.circle_filled(pt(r, 0.74, 0.26), side * 0.15, color);
        }
        Cm3Icon::Error => {
            // Warning triangle with exclamation
            let tri = vec![pt(r, 0.50, 0.14), pt(r, 0.88, 0.84), pt(r, 0.12, 0.84)];
            painter.add(Shape::closed_line(tri, stroke));
            painter.line_segment([pt(r, 0.50, 0.38), pt(r, 0.50, 0.62)], stroke);
            painter.circle_filled(pt(r, 0.50, 0.73), side * 0.05, color);
        }
        Cm3Icon::Close => {
            painter.line_segment([pt(r, 0.20, 0.20), pt(r, 0.80, 0.80)], stroke);
            painter.line_segment([pt(r, 0.80, 0.20), pt(r, 0.20, 0.80)], stroke);
        }
        Cm3Icon::Maximize => {
            let box_rect = Rect::from_min_max(pt(r, 0.18, 0.18), pt(r, 0.82, 0.82));
            painter.rect_stroke(box_rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);
            painter.line_segment([pt(r, 0.18, 0.32), pt(r, 0.82, 0.32)], stroke);
        }
        Cm3Icon::Collapse => {
            painter.line_segment([pt(r, 0.18, 0.54), pt(r, 0.82, 0.54)], stroke);
        }
        Cm3Icon::PopOut => {
            let box_rect = Rect::from_min_max(pt(r, 0.16, 0.32), pt(r, 0.68, 0.84));
            painter.rect_stroke(box_rect, CornerRadius::ZERO, thin, StrokeKind::Inside);
            painter.line_segment([pt(r, 0.46, 0.54), pt(r, 0.84, 0.16)], stroke);
            painter.line_segment([pt(r, 0.56, 0.16), pt(r, 0.84, 0.16)], stroke);
            painter.line_segment([pt(r, 0.84, 0.16), pt(r, 0.84, 0.44)], stroke);
        }
        Cm3Icon::Eye => {
            let top = vec![
                pt(r, 0.10, 0.50),
                pt(r, 0.32, 0.28),
                pt(r, 0.68, 0.28),
                pt(r, 0.90, 0.50),
            ];
            let bot = vec![
                pt(r, 0.10, 0.50),
                pt(r, 0.32, 0.72),
                pt(r, 0.68, 0.72),
                pt(r, 0.90, 0.50),
            ];
            painter.add(Shape::line(top, thin));
            painter.add(Shape::line(bot, thin));
            painter.circle_filled(r.center(), side * 0.13, color);
        }
        Cm3Icon::Lock => {
            let body = Rect::from_min_max(pt(r, 0.22, 0.46), pt(r, 0.78, 0.86));
            painter.rect_filled(body, CornerRadius::ZERO, color);
            let shackle = vec![
                pt(r, 0.34, 0.46),
                pt(r, 0.34, 0.26),
                pt(r, 0.50, 0.16),
                pt(r, 0.66, 0.26),
                pt(r, 0.66, 0.46),
            ];
            painter.add(Shape::line(shackle, stroke));
        }
        Cm3Icon::More => {
            for x in [0.28, 0.50, 0.72] {
                painter.circle_filled(pt(r, x, 0.50), side * 0.055, color);
            }
        }
        Cm3Icon::Solo => {
            painter.circle_stroke(pt(r, 0.24, 0.50), side * 0.10, stroke);
            painter.circle_filled(pt(r, 0.50, 0.50), side * 0.14, color);
            painter.circle_stroke(pt(r, 0.76, 0.50), side * 0.10, stroke);
        }
        Cm3Icon::ArrowUp => {
            painter.line_segment([pt(r, 0.50, 0.78), pt(r, 0.50, 0.20)], stroke);
            painter.add(Shape::line(
                vec![pt(r, 0.26, 0.46), pt(r, 0.50, 0.20), pt(r, 0.74, 0.46)],
                stroke,
            ));
        }
        Cm3Icon::ArrowDown => {
            painter.line_segment([pt(r, 0.50, 0.22), pt(r, 0.50, 0.80)], stroke);
            painter.add(Shape::line(
                vec![pt(r, 0.26, 0.54), pt(r, 0.50, 0.80), pt(r, 0.74, 0.54)],
                stroke,
            ));
        }
        Cm3Icon::ChevronDown => {
            painter.add(Shape::line(
                vec![pt(r, 0.22, 0.36), pt(r, 0.50, 0.66), pt(r, 0.78, 0.36)],
                Stroke::new(1.6, color),
            ));
        }
        Cm3Icon::ChevronRight => {
            painter.add(Shape::line(
                vec![pt(r, 0.36, 0.22), pt(r, 0.66, 0.50), pt(r, 0.36, 0.78)],
                Stroke::new(1.6, color),
            ));
        }
        Cm3Icon::ConvertToPath
        | Cm3Icon::ShapeText
        | Cm3Icon::ShapeGroup
        | Cm3Icon::ShapeRectangle
        | Cm3Icon::ShapeEllipse
        | Cm3Icon::ShapePolystar
        | Cm3Icon::ShapePath
        | Cm3Icon::ShapeFill
        | Cm3Icon::ShapeStroke
        | Cm3Icon::ShapeGradientFill
        | Cm3Icon::ShapeGradientStroke
        | Cm3Icon::ShapeTrim
        | Cm3Icon::ShapeRepeater
        | Cm3Icon::ShapeRoundCorners
        | Cm3Icon::ShapeTwist
        | Cm3Icon::ShapeZigZag
        | Cm3Icon::ShapePuckerBloat
        | Cm3Icon::ShapeWigglePaths
        | Cm3Icon::ShapeWiggleTransform
        | Cm3Icon::ShapeTextAnimator
        | Cm3Icon::ShapeOffsetPaths
        | Cm3Icon::ShapeMergePaths
        | Cm3Icon::Light
        | Cm3Icon::Particles => {
            debug_assert!(false, "SVG-backed icons return before the procedural match")
        }
    }
}
