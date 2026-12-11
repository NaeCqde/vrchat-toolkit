//! `vrchat-toolkit view`: the avatar rendered in 3D — a PNG snapshot, or an interactive window.
//!
//! The renderer itself is `vrchat-toolkit-viewer` (behind the `viewer` feature). A snapshot is the
//! deterministic part: the camera is auto-framed on the scene's AABB and the same renderer that
//! draws the window rasterises it, so a bundle always gives the same bytes.

use crate::cli::Out;
use crate::error::{Classify, Error, Result};
use crate::input::Source;
use crate::output::{Lines, Payload};
use anyhow::Context;
use serde_json::{json, Value};

/// The size a snapshot has when `--width` / `--height` are not given.
const DEFAULT_SNAPSHOT: u32 = 960;

/// The document `--json` prints: what was rendered and at what size.
fn document(doc: &Value) -> Lines {
    let mut lines = Lines::new();
    lines.add(format_args!(
        "{}  {} mesh(es), {} vertices, {} triangles",
        doc["bundle"].as_str().unwrap_or(""),
        doc["meshes"],
        doc["vertices"],
        doc["triangles"],
    ));
    match doc["png"].as_str() {
        Some(png) => lines.add(format_args!(
            "  wrote {} ({}x{})",
            png, doc["width"], doc["height"]
        )),
        None => lines.add(format_args!("  drawn in the 3D window")),
    }
    lines
}

/// What `view` was asked for: the parsed bundle, and where the snapshot goes when there is one.
pub struct Args<'a> {
    /// The bundle's bytes and the name they were given.
    pub bundle: &'a Source,
    /// The PNG to write; `None` opens the interactive window instead.
    pub out: Option<&'a Out>,
    /// The snapshot's width (`--width`), if given.
    pub width: Option<u32>,
    /// The snapshot's height (`--height`), if given.
    pub height: Option<u32>,
}

/// The size of a snapshot: the defaults, with `--width` / `--height` over them.
fn snapshot_size(width: Option<u32>, height: Option<u32>) -> Result<(u32, u32)> {
    let (w, h) = (
        width.unwrap_or(DEFAULT_SNAPSHOT),
        height.unwrap_or(DEFAULT_SNAPSHOT),
    );
    if w == 0 || h == 0 {
        return Err(Error::usage(
            "--width and --height must not be zero",
            "pass a size in pixels, e.g. --width 480 --height 480",
        ));
    }
    Ok((w, h))
}

/// The facts about a scene that both the window path and the PNG path report.
fn summary(label: &str, scene: &vrchat_toolkit_viewer::Scene) -> Value {
    json!({
        "bundle": label,
        "unityVersion": scene.unity_version,
        "meshes": scene.mesh_count,
        "activeMeshes": scene.active_mesh_count,
        "vertices": scene.vertex_count,
        "triangles": scene.triangle_count,
        "submeshes": scene.submeshes.len(),
        "bounds": { "min": scene.aabb_min, "max": scene.aabb_max },
    })
}

/// Run `vrchat-toolkit view`.
pub fn run(args: Args<'_>) -> Result<Payload> {
    // The output rules come first: they must fail before the bundle is parsed twice over.
    if args.out.is_none() && (args.width.is_some() || args.height.is_some()) {
        return Err(Error::usage(
            "--width and --height size a PNG, which needs --out",
            "pass --out <file.png>, or drop --width and --height",
        ));
    }
    let scene =
        vrchat_toolkit_viewer::load_scene_from_bytes(&args.bundle.bytes, args.bundle.label())
            .with_context(|| format!("loading the avatar in {}", args.bundle.label()))
            .input()?;
    let mut doc = summary(args.bundle.label(), &scene);

    match args.out {
        Some(out) => {
            let (width, height) = snapshot_size(args.width, args.height)?;
            let mut report = Lines::new();
            match out {
                Out::File(path) => {
                    vrchat_toolkit_viewer::render_scene_to_png(&scene, path, width, height)
                        .with_context(|| format!("writing the PNG {}", path.display()))
                        .write()?;
                    doc["png"] = json!(path.display().to_string());
                    report.add(format_args!("wrote {}", path.display()));
                }
                Out::Stdout => {
                    let bytes =
                        vrchat_toolkit_viewer::render_scene_to_png_bytes(&scene, width, height)
                            .with_context(|| "rendering the PNG")
                            .write()?;
                    doc["png"] = json!("-");
                    report.add(format_args!("wrote the PNG to stdout"));
                    doc["width"] = json!(width);
                    doc["height"] = json!(height);
                    let text = document(&doc);
                    return Ok(Payload::binary(doc, bytes, text));
                }
            }
            doc["width"] = json!(width);
            doc["height"] = json!(height);
            let text = document(&doc);
            Ok(Payload::with_report(doc, text, report))
        }
        None => {
            // Everything is parsed and reported first, so a failed load never opens a window.
            doc["png"] = Value::Null;
            let text = document(&doc);
            let mut report = Lines::new();
            report.add(format_args!("the window closes to exit"));
            vrchat_toolkit_viewer::run_scene(scene, args.bundle.label())
                .with_context(|| "running the 3D window")
                .io()?;
            Ok(Payload::with_report(doc, text, report))
        }
    }
}
