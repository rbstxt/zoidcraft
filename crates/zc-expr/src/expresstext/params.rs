//! The one list of ExpressText+ effector parameters: the inspector builds its rows from it and
//! new effectors take their values from it, so every row shown is a row the evaluator reads.
//! Keys and defaults match Zoidium `expresstext-properties.js`.

use super::EffectorKind;

/// Container row: letter numbering (`0` = per text, `1` = across texts).
pub const LETTERS_MODE_KEY: &str = "lettersMode";
/// Container row: Euler order of every letter's rotation.
pub const ROTATION_ORDER_KEY: &str = "rotationOrder";
pub const ROTATION_ORDERS: [&str; 6] = ["XYZ", "XZY", "YXZ", "YZX", "ZXY", "ZYX"];

/// How a parameter is edited.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EtInput {
    Toggle,
    Choice(&'static [&'static str]),
    Number(f64, f64),
    /// Stored in radians, shown in degrees.
    Degrees,
    Vector,
    /// Stored in radians, shown in degrees.
    Rotation,
    Scale,
    Text(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EtParam {
    pub key: &'static str,
    pub label: &'static str,
    pub input: EtInput,
    /// Scalar inputs use the first component.
    pub default: [f64; 3],
    pub hint: &'static str,
}

const ANY: f64 = 1.0e6;

const fn p(
    key: &'static str,
    label: &'static str,
    input: EtInput,
    default: f64,
    hint: &'static str,
) -> EtParam {
    EtParam {
        key,
        label,
        input,
        default: [default; 3],
        hint,
    }
}

const fn v(
    key: &'static str,
    label: &'static str,
    input: EtInput,
    default: [f64; 3],
    hint: &'static str,
) -> EtParam {
    EtParam {
        key,
        label,
        input,
        default,
        hint,
    }
}

const PIVOTS: &[&str] = &["Character", "Text"];
const AXES: &[&str] = &["X", "Y", "Z"];
const DELAY_ORDERS: &[&str] = &["Forward", "Reverse", "Center out", "Random"];
const FIELDS: &[&str] = &["Infinite", "Linear", "Box", "Sphere"];

/// `[enable, letters, strength]`, the rows every effector starts with.
macro_rules! head {
    ($k:literal, $max:expr) => {
        [
            p(
                concat!($k, "Enable"),
                "Enable",
                EtInput::Toggle,
                1.0,
                "Turns this effector off without removing it",
            ),
            p(
                concat!($k, "Letters"),
                "Letters",
                EtInput::Text(""),
                0.0,
                "Letter numbers such as 1,4,7-9. Empty affects every letter",
            ),
            p(
                concat!($k, "Strength"),
                "Strength",
                EtInput::Number(if $max > 100.0 { -ANY } else { 0.0 }, $max),
                100.0,
                "Percent of the effect applied",
            ),
        ]
    };
}

/// `[delay, delay order]`: time stagger between letters.
macro_rules! stagger {
    ($k:literal) => {
        [
            p(
                concat!($k, "Delay"),
                "Delay",
                EtInput::Number(0.0, ANY),
                0.0,
                "Frames between one letter and the next",
            ),
            p(
                concat!($k, "DelayOrder"),
                "Delay order",
                EtInput::Choice(DELAY_ORDERS),
                0.0,
                "Which letter starts first",
            ),
        ]
    };
}

/// `[field, field position, field size]`: the falloff volume.
macro_rules! field {
    ($k:literal) => {
        [
            p(
                concat!($k, "Field"),
                "Field",
                EtInput::Choice(FIELDS),
                0.0,
                "Falloff volume that limits which letters are affected",
            ),
            v(
                concat!($k, "FieldPosition"),
                "Field position",
                EtInput::Vector,
                [0.0; 3],
                "Center of the field",
            ),
            v(
                concat!($k, "FieldScale"),
                "Field size",
                EtInput::Vector,
                [100.0; 3],
                "Width, height and depth of the field",
            ),
        ]
    };
}

macro_rules! transform {
    ($k:literal) => {
        [
            v(
                concat!($k, "Position"),
                "Position",
                EtInput::Vector,
                [0.0; 3],
                "Position offset",
            ),
            v(
                concat!($k, "Rotation"),
                "Rotation",
                EtInput::Rotation,
                [0.0; 3],
                "Rotation offset",
            ),
            v(
                concat!($k, "Scale"),
                "Scale",
                EtInput::Scale,
                [1.0; 3],
                "Scale multiplier",
            ),
        ]
    };
}

macro_rules! pivot {
    ($k:literal) => {
        p(
            concat!($k, "Pivot"),
            "Pivot",
            EtInput::Choice(PIVOTS),
            0.0,
            "Rotate and scale about each letter or about the whole text",
        )
    };
}

type Groups = [&'static [EtParam]; 4];

const SHAKE: Groups = [
    &head!("shake", 100.0),
    &{
        let [a, b, c] = transform!("shake");
        [
            a,
            b,
            c,
            p(
                "shakeMode",
                "Mode",
                EtInput::Choice(&["Sine", "Noise"]),
                0.0,
                "",
            ),
            p(
                "shakeFrequency",
                "Frequency",
                EtInput::Number(0.0, ANY),
                1.0,
                "Cycles per second",
            ),
            p(
                "shakeOffset",
                "Offset",
                EtInput::Number(-ANY, ANY),
                0.0,
                "Phase shift in cycles",
            ),
            p(
                "shakeSeed",
                "Seed",
                EtInput::Number(0.0, ANY),
                1.0,
                "Noise variation",
            ),
            pivot!("shake"),
        ]
    },
    &stagger!("shake"),
    &field!("shake"),
];

const PLAIN: Groups = [
    &head!("plain", 100.0),
    &{
        let [a, b, c] = transform!("plain");
        [
            a,
            b,
            c,
            p(
                "plainInvertOdd",
                "Invert odd",
                EtInput::Toggle,
                0.0,
                "Mirror position and rotation on the 1st, 3rd, 5th… letter",
            ),
            pivot!("plain"),
        ]
    },
    &stagger!("plain"),
    &field!("plain"),
];

const RANDOM: Groups = [
    &head!("random", ANY),
    &[
        p(
            "randomMode",
            "Mode",
            EtInput::Choice(&["Uniform", "Gaussian", "Noise", "Turbulence", "Sorted"]),
            0.0,
            "",
        ),
        v(
            "randomPositionMin",
            "Position min",
            EtInput::Vector,
            [-10.0; 3],
            "",
        ),
        v(
            "randomPositionMax",
            "Position max",
            EtInput::Vector,
            [10.0; 3],
            "",
        ),
        v(
            "randomRotationMin",
            "Rotation min",
            EtInput::Rotation,
            [0.0; 3],
            "",
        ),
        v(
            "randomRotationMax",
            "Rotation max",
            EtInput::Rotation,
            [0.0; 3],
            "",
        ),
        v("randomScaleMin", "Scale min", EtInput::Scale, [1.0; 3], ""),
        v("randomScaleMax", "Scale max", EtInput::Scale, [1.0; 3], ""),
        p(
            "randomMinimum",
            "Minimum %",
            EtInput::Number(-ANY, ANY),
            0.0,
            "Lower end of the random draw",
        ),
        p(
            "randomMaximum",
            "Maximum %",
            EtInput::Number(-ANY, ANY),
            100.0,
            "Upper end of the random draw",
        ),
        p(
            "randomSynchronized",
            "Synchronized",
            EtInput::Toggle,
            0.0,
            "Share one value between position, rotation and scale",
        ),
        p(
            "randomIndexed",
            "Indexed",
            EtInput::Toggle,
            1.0,
            "Noise and Turbulence: sample each axis separately",
        ),
        p(
            "randomSpace",
            "Space",
            EtInput::Choice(&["Global", "UV"]),
            0.0,
            "Noise and Turbulence: pin the noise to the world or to the letter",
        ),
        p(
            "randomAnimationSpeed",
            "Anim speed",
            EtInput::Number(0.0, ANY),
            0.0,
            "Noise and Turbulence: how fast the noise moves",
        ),
        p(
            "randomNoiseScale",
            "Noise scale",
            EtInput::Number(0.0, ANY),
            100.0,
            "Noise and Turbulence: feature size",
        ),
        p("randomSeed", "Seed", EtInput::Number(0.0, ANY), 1.0, ""),
        pivot!("random"),
    ],
    &stagger!("random"),
    &field!("random"),
];

const FORMULA: Groups = [
    &head!("formula", ANY),
    &{
        let [a, b, c] = transform!("formula");
        [
            p(
                "formulaExpression",
                "Expression",
                EtInput::Text("sin(u*360*f+t*90)"),
                0.0,
                "u, id, count, t, f, falloff, px, py, pz; trig takes degrees",
            ),
            v(
                a.key,
                a.label,
                a.input,
                [0.0, 10.0, 0.0],
                "Position at formula value 1",
            ),
            b,
            c,
            p(
                "formulaFrequency",
                "Frequency",
                EtInput::Number(0.0, ANY),
                1.0,
                "The f variable",
            ),
            p(
                "formulaTime",
                "Time scale",
                EtInput::Number(-ANY, ANY),
                1.0,
                "Multiplies the t variable (seconds)",
            ),
            p(
                "formulaMinimum",
                "Minimum %",
                EtInput::Number(-ANY, ANY),
                0.0,
                "Output at formula value 0",
            ),
            p(
                "formulaMaximum",
                "Maximum %",
                EtInput::Number(-ANY, ANY),
                100.0,
                "Output at formula value 1",
            ),
        ]
    },
    &stagger!("formula"),
    &field!("formula"),
];

const DELAY: Groups = [
    &head!("delay", 100.0),
    &[
        p(
            "delayMode",
            "Mode",
            EtInput::Choice(&["Even", "Blend", "Spring"]),
            0.0,
            "How the trail catches up",
        ),
        p("delayPosition", "Position", EtInput::Toggle, 1.0, ""),
        p("delayRotation", "Rotation", EtInput::Toggle, 1.0, ""),
        p("delayScale", "Scale", EtInput::Toggle, 1.0, ""),
    ],
    &[],
    &field!("delay"),
];

const SPLINE: Groups = [
    &head!("spline", ANY),
    &[
        p(
            "splinePath",
            "Path",
            EtInput::Choice(&["Line", "Circle", "Helix"]),
            0.0,
            "",
        ),
        p(
            "splineMode",
            "Mode",
            EtInput::Choice(&["Step", "Falloff", "Relative"]),
            0.0,
            "How letters spread along the path",
        ),
        p(
            "splineTransform",
            "Transform",
            EtInput::Choice(&["Absolute", "Relative"]),
            0.0,
            "Place letters on the path, or move them by the offset only",
        ),
        p(
            "splineLength",
            "Length",
            EtInput::Number(0.0, ANY),
            100.0,
            "Line path",
        ),
        p(
            "splineRadius",
            "Radius",
            EtInput::Number(0.0, ANY),
            50.0,
            "Circle and Helix",
        ),
        p(
            "splineRadiusEnd",
            "End radius",
            EtInput::Number(0.0, ANY),
            50.0,
            "Helix",
        ),
        p(
            "splineHeight",
            "Height",
            EtInput::Number(0.0, ANY),
            100.0,
            "Helix",
        ),
        p(
            "splineTurns",
            "Turns",
            EtInput::Number(-ANY, ANY),
            1.0,
            "Helix",
        ),
        p(
            "splinePlane",
            "Plane",
            EtInput::Choice(&["XY", "XZ", "YZ"]),
            0.0,
            "Circle",
        ),
        v(
            "splineTilt",
            "Tilt",
            EtInput::Rotation,
            [0.0; 3],
            "Orientation of the path",
        ),
        p(
            "splineOffset",
            "Offset %",
            EtInput::Number(-ANY, ANY),
            0.0,
            "Animate to move letters along the path",
        ),
        p(
            "splineStart",
            "Start %",
            EtInput::Number(-ANY, ANY),
            0.0,
            "",
        ),
        p("splineEnd", "End %", EtInput::Number(-ANY, ANY), 100.0, ""),
        p(
            "splineReverse",
            "Reverse",
            EtInput::Toggle,
            0.0,
            "Walk the path backwards",
        ),
        p(
            "splineClamp",
            "Clamp",
            EtInput::Toggle,
            1.0,
            "Off wraps letters around the path",
        ),
        p(
            "splinePosition",
            "Move",
            EtInput::Toggle,
            1.0,
            "Move letters to the path",
        ),
        p(
            "splineRotation",
            "Align",
            EtInput::Toggle,
            1.0,
            "Turn letters along the path",
        ),
        p("splineHeading", "Heading", EtInput::Degrees, 0.0, ""),
        p("splinePitch", "Pitch", EtInput::Degrees, 0.0, ""),
        p("splineBank", "Bank", EtInput::Degrees, 0.0, ""),
    ],
    &stagger!("spline"),
    &field!("spline"),
];

const ORBIT: Groups = [
    &head!("orbit", 100.0),
    &[
        v(
            "orbitAngle",
            "Angle",
            EtInput::Rotation,
            [0.0; 3],
            "Revolves letters about their shared center",
        ),
        p(
            "orbitRadius",
            "Radius %",
            EtInput::Number(0.0, ANY),
            100.0,
            "",
        ),
    ],
    &stagger!("orbit"),
    &field!("orbit"),
];

const REPEATER: Groups = [
    &head!("repeater", 100.0),
    &[
        p(
            "repeaterMode",
            "Mode",
            EtInput::Choice(&["Linear", "Random", "Echo"]),
            0.0,
            "",
        ),
        p(
            "repeaterCopies",
            "Copies",
            EtInput::Number(0.0, 64.0),
            3.0,
            "",
        ),
        v(
            "repeaterOffset",
            "Offset",
            EtInput::Vector,
            [10.0, 0.0, 0.0],
            "Linear: step between copies",
        ),
        v(
            "repeaterRotation",
            "Rotation",
            EtInput::Rotation,
            [0.0; 3],
            "Added per copy",
        ),
        v(
            "repeaterScale",
            "Scale",
            EtInput::Scale,
            [1.0; 3],
            "Multiplied per copy",
        ),
        v(
            "repeaterRangeMin",
            "Range min",
            EtInput::Vector,
            [-10.0; 3],
            "Random: scatter volume",
        ),
        v(
            "repeaterRangeMax",
            "Range max",
            EtInput::Vector,
            [10.0; 3],
            "Random: scatter volume",
        ),
        p(
            "repeaterSeed",
            "Seed",
            EtInput::Number(0.0, ANY),
            1.0,
            "Random: variation",
        ),
        p(
            "repeaterLag",
            "Echo lag",
            EtInput::Number(0.0, ANY),
            2.0,
            "Echo: frames between copies",
        ),
        p(
            "repeaterFade",
            "Fade %",
            EtInput::Number(0.0, 100.0),
            50.0,
            "Opacity lost by the last copy",
        ),
    ],
    &stagger!("repeater"),
    &field!("repeater"),
];

const TWIST: Groups = [
    &head!("twist", 100.0),
    &[
        p(
            "twistAngle",
            "Angle",
            EtInput::Degrees,
            0.0,
            "Total twirl from the first letter to the last",
        ),
        p("twistAxis", "Axis", EtInput::Choice(AXES), 2.0, ""),
    ],
    &stagger!("twist"),
    &field!("twist"),
];

const WRAP: Groups = [
    &head!("wrap", 100.0),
    &[
        p(
            "wrapAmplitude",
            "Amplitude",
            EtInput::Number(-ANY, ANY),
            0.0,
            "Height of the wave",
        ),
        p(
            "wrapFrequency",
            "Frequency",
            EtInput::Number(0.0, ANY),
            1.0,
            "Waves across the text",
        ),
        p("wrapPhase", "Phase", EtInput::Degrees, 0.0, ""),
        p("wrapDirection", "Direction", EtInput::Choice(AXES), 1.0, ""),
    ],
    &stagger!("wrap"),
    &field!("wrap"),
];

const VORONOI: Groups = [
    &head!("voronoi", 100.0),
    &[
        p(
            "voronoiChunks",
            "Chunks",
            EtInput::Number(1.0, 64.0),
            8.0,
            "Pieces per letter",
        ),
        p(
            "voronoiExplode",
            "Explode",
            EtInput::Number(-ANY, ANY),
            0.0,
            "Distance the pieces fly out",
        ),
        v("voronoiSpin", "Spin", EtInput::Rotation, [0.0; 3], ""),
        p(
            "voronoiScatter",
            "Scatter",
            EtInput::Number(0.0, ANY),
            0.0,
            "Random extra displacement",
        ),
        p(
            "voronoiGravity",
            "Gravity",
            EtInput::Number(-ANY, ANY),
            0.0,
            "Pulls pieces down",
        ),
        p("voronoiSeed", "Seed", EtInput::Number(0.0, ANY), 1.0, ""),
    ],
    &stagger!("voronoi"),
    &field!("voronoi"),
];

impl EffectorKind {
    /// Every parameter of this effector in panel order.
    pub fn params(self) -> impl Iterator<Item = &'static EtParam> {
        let groups: &'static Groups = match self {
            Self::Shake => &SHAKE,
            Self::Plain => &PLAIN,
            Self::Random => &RANDOM,
            Self::Formula => &FORMULA,
            Self::Delay => &DELAY,
            Self::Spline => &SPLINE,
            Self::Orbit => &ORBIT,
            Self::Repeater => &REPEATER,
            Self::Twist => &TWIST,
            Self::Wrap => &WRAP,
            Self::Voronoi => &VORONOI,
        };
        groups.iter().flat_map(|group| group.iter())
    }

    /// Display name used for effector rows and new effector objects.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Shake => "Shake",
            Self::Plain => "Plain",
            Self::Random => "Random",
            Self::Formula => "Formula",
            Self::Delay => "Delay",
            Self::Spline => "Spline",
            Self::Orbit => "Orbit",
            Self::Repeater => "Repeater",
            Self::Twist => "Twist",
            Self::Wrap => "Wrap",
            Self::Voronoi => "Voronoi",
        }
    }
}
