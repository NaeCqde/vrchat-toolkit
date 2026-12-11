//! `vrchat-toolkit avatar-id`: the VRChat avatar ID a bundle carries, and the platform it was
//! built for.
//!
//! The ID is what the scan compares against the avatar record it is uploaded to. A bundle that
//! holds none is reported as `none` (`null` in `--json`); one that holds several is a failure and
//! not a guess.

use crate::error::{Classify, Result};
use crate::input::Source;
use crate::output::{Lines, Payload};
use serde_json::{json, Value};
use vrchat_toolkit_vrca as vrca;

/// The human-readable form of one `avatar-id` document. A bundle that holds no ID (one that was
/// stripped, or an editor build whose `blueprintId` was never set) says `none`.
fn text(doc: &Value) -> Lines {
    let mut lines = Lines::new();
    lines.add(format_args!(
        "{}  {}",
        doc["avatarId"].as_str().unwrap_or("none"),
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
