//! `vrchat-toolkit set-avatar-id`: rewrite the avatar ID a bundle carries, and with it the `CAB-`
//! name that follows.
//!
//! The bundle is rewritten in memory and only then written out, so a failure leaves nothing behind.
//! Without `--out` the file goes next to the input as `<new-id>.vrca`, and an existing file is never
//! overwritten: a second run writes `<new-id> (1).vrca`.

use crate::cli::Out;
use crate::error::{Classify, Result};
use crate::input::Source;
use crate::output::{Lines, Payload};
use anyhow::Context;
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use vrchat_toolkit_vrca as vrca;

/// Arguments of `vrchat-toolkit set-avatar-id`.
pub struct Args<'a> {
    /// The bundle's bytes and the name they were given.
    pub bundle: &'a Source,
    /// The ID to write (`--json` already refused anything that is not one).
    pub new_id: &'a str,
    /// Where to write the rewritten bundle; `None` writes it next to the input.
    pub out: Option<&'a Out>,
    /// Merge the blocks into the single LZMA block Unity produces.
    pub single_block: bool,
}

/// The directory the rewritten bundle goes to when `--out` is not given: next to the input
/// (in the current directory for stdin).
fn default_dir(bundle: &Source) -> PathBuf {
    if bundle.label() == "-" {
        PathBuf::from(".")
    } else {
        Path::new(bundle.label())
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }
}

/// Write the rewritten bundle exactly at `path`, replacing whatever is there.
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

/// Write next to the input as `<new-id>.vrca`, `<new-id> (1).vrca`, ... and return the name used.
///
/// The file is created with `create_new`, not after an `exists()` check: a name that is already
/// taken — including one an attacker pre-created, even as a dangling symlink — is stepped over
/// atomically, so the rewrite can never be tricked into following a link or overwriting a file.
async fn write_next_to(bundle: &Source, new_id: &str, bytes: &[u8]) -> Result<PathBuf> {
    let dir = default_dir(bundle);
    if !dir.as_os_str().is_empty() {
        tokio::fs::create_dir_all(&dir)
            .await
            .with_context(|| format!("creating {}", dir.display()))
            .write()?;
    }
    let mut n = 0u64;
    loop {
        let path = if n == 0 {
            dir.join(format!("{new_id}.vrca"))
        } else {
            dir.join(format!("{new_id} ({n}).vrca"))
        };
        n += 1;
        let opened = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await;
        let mut file = match opened {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(anyhow::Error::new(e).context(format!("writing {}", path.display())))
                    .write();
            }
        };
        if let Err(e) = file.write_all(bytes).await {
            return Err(anyhow::Error::new(e).context(format!("writing {}", path.display())))
                .write();
        }
        return Ok(path);
    }
}

/// The human-readable form of one `set-avatar-id` document.
fn text(doc: &Value) -> Lines {
    let mut lines = Lines::new();
    lines.add(format_args!(
        "{} -> {}",
        doc["oldId"].as_str().unwrap_or(""),
        doc["newId"].as_str().unwrap_or(""),
    ));
    if let (Some(old), Some(new)) = (doc["oldCab"].as_str(), doc["newCab"].as_str()) {
        lines.add(format_args!("  {} -> {}", old, new));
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
        new_id: Some(args.new_id.to_owned()),
        single_block: args.single_block,
        ..vrca::Options::default()
    };
    let (bytes, report) = vrca::rewrite(&args.bundle.bytes, &options).input()?;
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
        "singleBlock": args.single_block,
    });

    // `--out -`: the rewritten bundle is stdout's payload and the facts go to stderr with it.
    if matches!(args.out, Some(Out::Stdout)) {
        doc["out"] = json!("-");
        let lines = text(&doc);
        return Ok(Payload::binary(doc, bytes, lines));
    }
    let path = match args.out {
        Some(Out::File(path)) => {
            write(path, &bytes).await?;
            path.clone()
        }
        _ => write_next_to(args.bundle, args.new_id, &bytes).await?,
    };
    doc["out"] = json!(path.display().to_string());
    let lines = text(&doc);
    Ok(Payload::new(doc, lines))
}
