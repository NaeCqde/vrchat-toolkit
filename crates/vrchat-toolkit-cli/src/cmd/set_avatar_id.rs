//! `vrchat-toolkit set-avatar-id`: rewrite the avatar ID a bundle carries, and with it the `CAB-`
//! name that follows, or take the ID out of it (`--clear`).
//!
//! Two write paths: while the ID keeps its length the bundle is patched where the names stand (the
//! fast path, [`vrca::rewrite`]); a bundle that holds no ID, or one that is being cleared, gets a
//! name of another length, so its serialized files are written again ([`vrca::write_id`]).
//!
//! The bundle is rewritten in memory and only then written out, so a failure leaves nothing behind.
//! Without `--out` the file goes next to the input as `<new-id>.vrca`, and an existing file is never
//! overwritten: a second run writes `<new-id> (2).vrca`.

use crate::cli::Out;
use crate::error::{Classify, Result};
use crate::input::Source;
use crate::output::{Lines, Payload};
use anyhow::Context;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use vrchat_toolkit_vrca as vrca;

/// Arguments of `vrchat-toolkit set-avatar-id`.
pub struct Args<'a> {
    /// The bundle's bytes and the name they were given.
    pub bundle: &'a Source,
    /// The ID to write (`--json` already refused anything that is not one); `None` with `clear`.
    pub new_id: Option<&'a str>,
    /// Remove the ID from the bundle instead of writing one.
    pub clear: bool,
    /// Where to write the rewritten bundle; `None` writes it next to the input.
    pub out: Option<&'a Out>,
    /// Merge the blocks into the single LZMA block Unity produces.
    pub single_block: bool,
}

/// Where the rewritten bundle goes when `--out` is not given: `<new-id>.vrca` next to the input
/// (in the current directory for stdin), with `(2)`, `(3)`, ... when that name is taken (the same
/// spelling the avatar uploader uses for a bundle it has already written).
fn default_out(bundle: &Source, new_id: Option<&str>) -> PathBuf {
    let dir = if bundle.label() == "-" {
        PathBuf::from(".")
    } else {
        Path::new(bundle.label())
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    let stem = new_id.map_or_else(
        || {
            let stem = Path::new(bundle.label())
                .file_stem()
                .map_or_else(|| "bundle".to_owned(), |s| s.to_string_lossy().into_owned());
            format!("{stem}-noid")
        },
        str::to_owned,
    );
    let mut path = dir.join(format!("{stem}.vrca"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).vrca"));
        n += 1;
    }
    path
}

/// Write the rewritten bundle, exactly here.
async fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        tokio::fs::create_dir_all(dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))
            .write()?;
    }
    tokio::fs::write(path, bytes)
        .await
        .with_context(|| format!("writing {}", path.display()))
        .write()
}

/// The human-readable form of one `set-avatar-id` document.
fn text(doc: &Value) -> Lines {
    let mut lines = Lines::new();
    lines.add(format_args!(
        "{} -> {}",
        doc["oldId"].as_str().unwrap_or("none"),
        doc["newId"].as_str().unwrap_or("none"),
    ));
    if let (Some(old), Some(new)) = (doc["oldCab"].as_str(), doc["newCab"].as_str()) {
        lines.add(format_args!("  {} -> {}", old, new));
    }
    if doc["cleared"].as_bool() == Some(true) {
        lines.add(format_args!(
            "  cleared the ID (the nil UUID is written where it stood)"
        ));
    }
    if let Some(build) = doc["buildNumber"].as_str() {
        lines.add(format_args!("  build {}", build));
    }
    lines.add(format_args!(
        "  {} ID and {} CAB replacements",
        doc["idReplacements"], doc["cabReplacements"],
    ));
    if doc["singleBlock"].as_bool() == Some(true) {
        lines.add(format_args!("  one LZMA block"));
    }
    match doc["out"].as_str() {
        Some("-") => lines.add(format_args!("  wrote the bundle to stdout")),
        Some(path) => lines.add(format_args!("  wrote {}", path)),
        None => {}
    }
    lines
}

/// Run `vrchat-toolkit set-avatar-id`.
pub async fn run(args: Args<'_>) -> Result<Payload> {
    let options = vrca::Options {
        new_id: args.new_id.map(str::to_owned),
        single_block: args.single_block,
        ..vrca::Options::default()
    };
    // A bundle without an ID, and one being cleared, cannot be patched in place: its names change
    // length, so the serialized files are written again.
    let empty = vrca::avatar_id(&args.bundle.bytes).input()?.is_none();
    let (bytes, report) = if args.clear || empty {
        let id = args.new_id.filter(|_| !args.clear);
        vrca::write_id_with(&args.bundle.bytes, id, &options).input()?
    } else {
        vrca::rewrite(&args.bundle.bytes, &options).input()?
    };
    let mut doc = json!({
        "bundle": args.bundle.label(),
        "out": Value::Null,
        "oldId": report.old_id,
        "newId": report.new_id,
        "oldCab": report.old_cab,
        "newCab": report.new_cab,
        "buildNumber": report.build_number,
        "idReplacements": report.id_replacements,
        "cabReplacements": report.cab_replacements,
        "cleared": report.cleared,
        "singleBlock": args.single_block,
    });

    // `--out -`: the rewritten bundle is stdout's payload and the facts go to stderr with it.
    if matches!(args.out, Some(Out::Stdout)) {
        doc["out"] = json!("-");
        let lines = text(&doc);
        return Ok(Payload::binary(doc, bytes, lines));
    }
    let path = match args.out {
        Some(Out::File(path)) => path.clone(),
        _ => default_out(args.bundle, args.new_id.filter(|_| !args.clear)),
    };
    write(&path, &bytes).await?;
    doc["out"] = json!(path.display().to_string());
    let lines = text(&doc);
    Ok(Payload::new(doc, lines))
}
