//! `vrchat-toolkit avatar-id`: the VRChat avatar ID a bundle carries, and the platform it was
//! built for.
//!
//! The ID is what the scan compares against the avatar record it is uploaded to, so a bundle that
//! holds none, or several, is a failure and not a guess.

use crate::error::{Classify, Result};
use crate::input::Source;
use crate::output::{Lines, Payload};
use serde_json::{json, Value};
use vrchat_toolkit_vrca as vrca;

/// The human-readable form of one `avatar-id` document.
fn text(doc: &Value) -> Lines {
    let mut lines = Lines::new();
    lines.add(format_args!(
        "{}  {}",
        doc["avatarId"].as_str().unwrap_or(""),
        doc["platform"].as_str().unwrap_or("unknown platform"),
    ));
    lines
}

/// Run `vrchat-toolkit avatar-id`.
pub fn run(src: &Source) -> Result<Payload> {
    let id = vrca::avatar_id(&src.bytes).input()?;
    let platform = vrca::platform(&src.bytes).map(vrca::Platform::name);
    let doc = json!({
        "bundle": src.label(),
        "avatarId": id,
        "platform": platform,
    });
    let lines = text(&doc);
    Ok(Payload::new(doc, lines))
}
