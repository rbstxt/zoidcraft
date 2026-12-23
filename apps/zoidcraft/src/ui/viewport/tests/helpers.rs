use super::*;

pub(crate) fn test_static_prop(v: Value) -> SessionProperty {
    SessionProperty {
        animated: false,
        expression: None,
        default_value: v,
        keyframes: Vec::new(),
    }
}
