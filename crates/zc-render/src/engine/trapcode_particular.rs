use super::*;

/// Returns the local emitter-space birth offset for a Particular particle.
///
/// Zoidium indexes emitter types as `0 = point`, `1 = box`, `2 = sphere`.
/// The sphere is a filled volume rather than a shell or a flat disk.
pub(super) fn particular_spawn_offset(
    emitter_shape: u32,
    jitter: Vec3,
    volume_random: f32,
    emitter_size: Vec3,
) -> Vec3 {
    match emitter_shape {
        1 => jitter * emitter_size * 0.5,
        2 => {
            let len = jitter.length();
            if len <= 1e-6 {
                Vec3::ZERO
            } else {
                let radial = volume_random.clamp(0.0, 1.0).cbrt();
                (jitter / len) * emitter_size * (0.5 * radial)
            }
        }
        _ => Vec3::ZERO,
    }
}
