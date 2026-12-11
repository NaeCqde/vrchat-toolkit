//! The clap command surface of `vrchat-toolkit`.

use crate::input::Format;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::str::FromStr;

/// `vrchat-toolkit`: VRChat avatar rig inspection and `.unitypackage` export.
///
/// `--json` is global: `vrchat-toolkit --json avatar B` and `vrchat-toolkit avatar B --json` are the same
/// command. Without it the human-readable form goes to stderr, and stdout stays empty unless
/// the command produces a file that goes there (`--out -`).
#[derive(Debug, Parser)]
#[command(name = "vrchat-toolkit", version, about, long_about = None)]
pub struct Cli {
    /// Print exactly one JSON document on stdout instead of the human text on stderr.
    #[arg(long, global = true)]
    pub json: bool,
    /// The format of a `-` input when stdin cannot be sniffed.
    #[arg(long = "as", global = true, value_name = "bundle|package|json")]
    pub as_format: Option<Format>,
    /// The subcommand to run.
    #[command(subcommand)]
    pub cmd: Cmd,
}

/// Where a produced file goes: a path exactly as given, or stdout for `-`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// The produced file is the payload of stdout (refused together with `--json`).
    Stdout,
    /// The produced file is written here.
    File(PathBuf),
}

impl FromStr for Out {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> std::result::Result<Out, Self::Err> {
        Ok(if s == "-" {
            Out::Stdout
        } else {
            Out::File(PathBuf::from(s))
        })
    }
}

/// One `vrchat-toolkit` subcommand.
#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Avatars: humanoid bones resolved to rig nodes by bone name.
    Avatar {
        /// The bundle (`-` = stdin).
        bundle: PathBuf,
    },
    /// Avatars: VRChat's performance statistics and the rank they imply.
    Stats {
        /// The bundle (`-` = stdin).
        bundle: PathBuf,
    },
    /// Avatars: the VRChat avatar ID embedded in the bundle and the platform it was built for.
    AvatarId {
        /// The bundle (`-` = stdin).
        bundle: PathBuf,
    },
    /// Avatars: rewrite the embedded avatar ID, and the `CAB-` name that follows it.
    SetAvatarId {
        /// The bundle (`-` = stdin).
        bundle: PathBuf,
        /// The ID to write (`avtr_` + UUID); omit it with `--clear`.
        new_id: Option<String>,
        /// Remove the avatar ID instead of writing one (default output: `<stem>-noid.vrca` next to
        /// the input). The nil UUID `avtr_00000000-0000-0000-0000-000000000000` is written where the
        /// ID stood, so the name keeps its length; `avatar-id` then reads no ID at all.
        #[arg(long, conflicts_with = "new_id", required_unless_present = "new_id")]
        clear: bool,
        /// Where to write the rewritten bundle (default: `<new-id>.vrca` next to the input, or
        /// `<stem>-noid.vrca` with `--clear`; `-` = stdout).
        #[arg(long)]
        out: Option<Out>,
        /// Merge the blocks into the single LZMA block Unity produces, instead of re-encoding only
        /// the blocks that changed.
        #[arg(long)]
        single_block: bool,
    },
    /// Show the avatar in 3D: a PNG snapshot with `--out`, else an interactive window.
    #[cfg(feature = "viewer")]
    View {
        /// The bundle (`-` = stdin).
        bundle: PathBuf,
        /// Write a PNG snapshot here instead of opening a window (`-` = stdout).
        #[arg(long, value_name = "file.png")]
        out: Option<Out>,
        /// The PNG's width in pixels (default: 960; needs `--out`).
        #[arg(long, value_name = "px")]
        width: Option<u32>,
        /// The PNG's height in pixels (default: 960; needs `--out`).
        #[arg(long, value_name = "px")]
        height: Option<u32>,
    },
    /// Write the bundle as a `.unitypackage`, and with `--assets-dir` also as a project tree.
    Restore {
        /// The bundle (`-` = stdin).
        bundle: PathBuf,
        /// The `.unitypackage` to write (default: `output.unitypackage`; `-` = stdout).
        #[arg(long)]
        out: Option<Out>,
        /// Also write the project tree (`Assets/...` plus `.meta` files) there
        /// (default when given without a value: `output`).
        #[arg(long, num_args = 0..=1, default_missing_value = "output")]
        assets_dir: Option<PathBuf>,
        /// JSON map: compiled shader name -> shader asset guid (`-` = stdin), layered over the
        /// shipped table.
        #[arg(long)]
        shader_map: Option<PathBuf>,
        /// JSON map: `Assembly:Namespace.Class` -> script asset guid (`-` = stdin), layered over
        /// the shipped table.
        #[arg(long)]
        script_map: Option<PathBuf>,
    },
    /// Collect the shader and script tables from a project folder (`Assets` or above), a
    /// `.unitypackage` or a `.zip`, and write `shader-map.json` and `script-map.json`.
    Map {
        /// A project folder, a `.unitypackage` or a `.zip` (`-` = a package on stdin).
        #[arg(required = true, num_args = 1..)]
        inputs: Vec<PathBuf>,
        /// Where to write the tables (default: `output`).
        #[arg(long, default_value = "output")]
        out: PathBuf,
        /// Start from this shader map instead of the shipped table.
        #[arg(long)]
        shader_map: Option<PathBuf>,
        /// Start from this script map instead of the shipped table.
        #[arg(long)]
        script_map: Option<PathBuf>,
    },
    /// List the entries of a `.unitypackage` and check its structure.
    PackageRead {
        /// The package (`-` = stdin).
        file: PathBuf,
    },
    /// Extract a `.unitypackage` to `<out>/<guid>/{asset,asset.meta,pathname,preview.png}`.
    PackageUnpack {
        /// The package (`-` = stdin).
        file: PathBuf,
        /// Output directory (default: `output`).
        #[arg(long, default_value = "output")]
        out: PathBuf,
    },
}

impl Cmd {
    /// The subcommand name as typed on the command line.
    pub fn name(&self) -> &'static str {
        match self {
            Cmd::Avatar { .. } => "avatar",
            Cmd::AvatarId { .. } => "avatar-id",
            Cmd::SetAvatarId { .. } => "set-avatar-id",
            Cmd::Stats { .. } => "stats",
            #[cfg(feature = "viewer")]
            Cmd::View { .. } => "view",
            Cmd::Restore { .. } => "restore",
            Cmd::PackageRead { .. } => "package-read",
            Cmd::PackageUnpack { .. } => "package-unpack",
            Cmd::Map { .. } => "map",
        }
    }
}
