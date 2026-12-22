//! `bench`: times frame rendering over a few built-in scenes so changes can be compared.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use zc_project::{
    AssetKind, CustomPbrMaterial, DrawOp, Layer, LayerKind, LightData, LightKind, MaterialSpec,
    Object3D, Object3DKind, PresetShapeKind, Project, PropertyKeyframe, PropertyTrack,
    PropertyValue, Shape2DKind, Shape2DNode, Shape3DKind, Uuid, VideoTrack, create_custom_shader,
    create_effect_by_id,
};
use zc_render::{ProjectRenderEngine, readback_rgba8_with_staging};

/// Frames rendered before timing starts, so pipelines and caches are warm.
const WARMUP_FRAMES: u32 = 3;
/// A slow GPU stops a scene early instead of running for minutes.
const SCENE_TIME_LIMIT: Duration = Duration::from_secs(8);

pub fn run(width: u32, height: u32, frames: u32, save_frames: Option<&Path>) -> Result<(), String> {
    let mut engine = ProjectRenderEngine::new_headless()
        .map_err(|e| format!("failed to initialize headless GPU renderer: {e}"))?;
    println!("{width}x{height}, median ms per frame");
    println!(
        "{:<16} {:>8} {:>8} {:>7}",
        "scene", "cpu", "total", "frames"
    );
    for (name, project) in scenes()? {
        let (cpu, total) = time_scene(&mut engine, name, &project, [width, height], frames)?;
        println!(
            "{name:<16} {:>8.2} {:>8.2} {:>7}",
            median(&cpu),
            median(&total),
            total.len()
        );
        if let Some(dir) = save_frames {
            save_frame(
                &mut engine,
                &project,
                width,
                height,
                &dir.join(format!("{name}.png")),
            )?;
        }
    }
    Ok(())
}

/// Returns per-frame milliseconds until the frame is submitted, and until its pixels are read back.
fn time_scene(
    engine: &mut ProjectRenderEngine,
    name: &str,
    project: &Project,
    [width, height]: [u32; 2],
    frames: u32,
) -> Result<(Vec<f64>, Vec<f64>), String> {
    let plugins = super::build_plugins_for_project(project);
    let mut staging = None;
    let mut pixels = Vec::new();
    let (mut cpu, mut total) = (Vec::new(), Vec::new());
    let scene_start = Instant::now();
    for frame in 0..WARMUP_FRAMES + frames.max(1) {
        let start = Instant::now();
        engine
            .render_frame_to_texture(project, &plugins, f64::from(frame), width, height)
            .map_err(|e| format!("{name}: render failed at frame {frame}: {e}"))?;
        let submitted = start.elapsed();
        let target = engine.output_target().ok_or("no rendered output")?;
        readback_rgba8_with_staging(&engine.ctx, target, &mut staging, &mut pixels)
            .map_err(|e| format!("{name}: readback failed: {e}"))?;
        if frame >= WARMUP_FRAMES {
            cpu.push(submitted.as_secs_f64() * 1000.0);
            total.push(start.elapsed().as_secs_f64() * 1000.0);
            if scene_start.elapsed() > SCENE_TIME_LIMIT {
                break;
            }
        }
    }
    Ok((cpu, total))
}

fn median(samples: &[f64]) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

fn save_frame(
    engine: &mut ProjectRenderEngine,
    project: &Project,
    width: u32,
    height: u32,
    out: &Path,
) -> Result<(), String> {
    let plugins = super::build_plugins_for_project(project);
    let rgba = engine
        .render_frame_rgba8(project, &plugins, 30.0, width, height)
        .map_err(|e| e.to_string())?;
    image::save_buffer(out, &rgba, width, height, image::ColorType::Rgba8)
        .map_err(|e| format!("failed to save {}: {e}", out.display()))
}

fn scenes() -> Result<Vec<(&'static str, Project)>, String> {
    let mut image_png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_fn(1280, 720, |x, y| {
        image::Rgba([(x / 5) as u8, (y / 3) as u8, ((x ^ y) & 0xFF) as u8, 255])
    })
    .write_to(&mut image_png, image::ImageFormat::Png)
    .map_err(|e| format!("failed to encode the bench image: {e}"))?;
    let image_png = image_png.into_inner();

    Ok(vec![
        ("2d-layers", project_with(layers_2d(), &image_png)),
        ("2d-effects", project_with(layers_effects()?, &image_png)),
        (
            "3d-static",
            project_with(vec![scene_3d(120, false)], &image_png),
        ),
        (
            "3d-animated",
            project_with(vec![scene_3d(40, true)], &image_png),
        ),
        ("motion-blur", motion_blur(&image_png)),
    ])
}

/// Starter project with one track per layer, bottom first. Image layers show `image_png`.
fn project_with(layers: Vec<Layer>, image_png: &[u8]) -> Project {
    let mut project = Project::new_cm3_default();
    let asset = project.insert_binary_asset(AssetKind::Image, "bench.png", image_png.to_vec());
    let template = project.sequence.video_tracks.remove(0);
    for mut layer in layers {
        if let LayerKind::Image { image } = &mut layer.kind {
            *image = Some(asset.clone());
        }
        let mut track = VideoTrack {
            id: Uuid::new_v4(),
            ..template.clone()
        };
        track.clips[0].id = Uuid::new_v4();
        track.clips[0].layer = layer;
        project.sequence.video_tracks.push(track);
    }
    for plugin in ["native-fx", "sglow-hq-v2-preview", "expressions-plus"] {
        project.plugin_requirements.insert(plugin.to_owned());
    }
    project
}

/// Linear animation from `from` at frame 0 to `to` at frame 180.
fn animate(from: PropertyValue, to: PropertyValue) -> PropertyTrack {
    let mut track = PropertyTrack::constant(from.clone());
    track.animated = true;
    track.keyframes = vec![
        PropertyKeyframe::linear(0.0, from),
        PropertyKeyframe::linear(180.0, to),
    ];
    track
}

fn image_layer() -> Layer {
    Layer::new("Image", LayerKind::Image { image: None }, [1920, 1080])
}

fn text_layer(text: &str) -> Layer {
    let kind = LayerKind::Text2D {
        text: text.to_owned(),
        font: None,
        size: 120,
        shapes: Vec::new(),
    };
    Layer::new(text, kind, [1920, 1080])
}

fn shape_layer(index: u32) -> Layer {
    let t = f64::from(index);
    let color = PropertyValue::ColorRgba([0.9 - t * 0.07, 0.2 + t * 0.06, 0.5, 0.9]);
    let node = Shape2DNode {
        id: Uuid::new_v4(),
        name: "Shape".to_owned(),
        kind: Shape2DKind::Group {
            children: Vec::new(),
        },
        position: PropertyTrack::vec2([0.0, 0.0]),
        rotation: PropertyTrack::number(0.0),
        scale: PropertyTrack::vec2([1.0, 1.0]),
        operations: vec![DrawOp::Fill {
            color: PropertyTrack::constant(color),
        }],
        preserved: BTreeMap::new(),
    };
    let preset = if index.is_multiple_of(2) {
        PresetShapeKind::Rectangle
    } else {
        PresetShapeKind::Ellipse
    };
    let kind = LayerKind::PresetShape2D {
        preset,
        shapes: vec![node],
    };
    let mut layer = Layer::new("Shape", kind, [1920, 1080]);
    let x = t * 160.0 - 800.0;
    layer.position = animate(
        PropertyValue::Vec2([x, -300.0]),
        PropertyValue::Vec2([x, 300.0]),
    );
    layer.rotation = animate(PropertyValue::Number(0.0), PropertyValue::Number(6.0));
    layer
}

fn layers_2d() -> Vec<Layer> {
    let mut layers = vec![image_layer()];
    layers.extend((0..10).map(shape_layer));
    layers[5].blending = "BLEND_MULTIPLY".to_owned();
    layers[8].blending = "BLEND_SCREEN".to_owned();
    layers[9].opacity = PropertyTrack::number(0.0);
    layers.push(text_layer("ZoidCraft"));
    let mut title = text_layer("Frame bench");
    title.opacity = animate(PropertyValue::Number(1.0), PropertyValue::Number(0.2));
    title.position = PropertyTrack::vec2([0.0, -350.0]);
    layers.push(title);
    layers
}

fn layers_effects() -> Result<Vec<Layer>, String> {
    let effect = |id: &str| create_effect_by_id(id).ok_or(format!("unknown effect {id}"));
    let mut background = image_layer();
    let mut blur = effect("gaussianblur")?;
    blur.params.insert(
        "delta".to_owned(),
        animate(PropertyValue::Number(0.5), PropertyValue::Number(6.0)),
    );
    background.effects = vec![blur, effect("hueshift")?];

    let mut title = text_layer("Effects");
    title.effects = vec![effect("dropshadow")?, effect("bloom")?];
    let mut glow = shape_layer(4);
    glow.effects = vec![effect("sglow")?];

    let mut grade = Layer::new("Grade", LayerKind::Adjustment, [1920, 1080]);
    grade.effects = vec![
        create_custom_shader(
            "Vignette",
            "precision mediump float; varying vec2 vUv; uniform sampler2D tDiffuse; uniform float time;
             void main() { vec4 c = texture2D(tDiffuse, vUv);
             float v = smoothstep(0.9, 0.3, distance(vUv, vec2(0.5)) + 0.05 * sin(time));
             gl_FragColor = vec4(c.rgb * v, c.a); }",
        ),
        effect("brightnesscontrast")?,
    ];
    Ok(vec![background, title, glow, grade])
}

/// Lit grid of `count` primitives with a moving camera. `animated` also spins every object.
fn scene_3d(count: u32, animated: bool) -> Layer {
    let mut camera = Object3D::new_perspective_camera();
    camera.position = animate(
        PropertyValue::Vec3([-15.0, 10.0, 80.0]),
        PropertyValue::Vec3([15.0, 10.0, 70.0]),
    );
    let mut point = LightData::for_kind(LightKind::Point);
    point.intensity = PropertyTrack::number(0.5);
    let mut point = Object3D::new("Point", Object3DKind::Light(Box::new(point)));
    point.position = PropertyTrack::vec3([-20.0, 20.0, 30.0]);
    let mut objects = vec![
        camera,
        Object3D::new_spot_light(),
        point,
        Object3D::new_text_3d("bench"),
    ];
    for i in 0..count {
        let shape = match i % 3 {
            0 => Shape3DKind::Box {
                size: [4.0, 4.0, 4.0],
            },
            1 => Shape3DKind::Sphere {
                radius: 2.5,
                width_segments: 32,
                height_segments: 24,
            },
            _ => Shape3DKind::Donut {
                radius: 2.0,
                tube: 0.8,
                radial_segments: 16,
                tubular_segments: 32,
            },
        };
        let mut object = Object3D::new_shape_3d(format!("Object {i}"), shape);
        let (column, row) = (f64::from(i % 15), f64::from(i / 15));
        object.position = PropertyTrack::vec3([column * 7.0 - 49.0, row * 7.0 - 24.0, -10.0]);
        object.material = Some(MaterialSpec::CustomPbr(Box::new(CustomPbrMaterial {
            color: PropertyTrack::color([column / 15.0, 0.6, 1.0 - row / 8.0]),
            ..Default::default()
        })));
        if animated {
            object.rotation = animate(
                PropertyValue::Vec3([0.0, 0.0, 0.0]),
                PropertyValue::Vec3([6.0, 9.0, f64::from(i)]),
            );
        }
        objects.push(object);
    }
    Layer::new_scene_3d([1920, 1080], objects)
}

fn motion_blur(image_png: &[u8]) -> Project {
    let mut layers = vec![image_layer(), scene_3d(10, false)];
    layers.extend((0..3).map(shape_layer));
    let mut project = project_with(layers, image_png);
    project.sequence.motion_blur.enabled = true;
    project.sequence.motion_blur.samples = PropertyTrack::number(8.0);
    project
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_bench_scene_renders_a_frame() {
        super::run(64, 36, 1, None).expect("bench must render every scene");
    }
}
