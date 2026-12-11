//! `vrchat-toolkit`: the VRChat side of the Unity tooling — humanoid rig inspection and
//! `.unitypackage` restore from an avatar bundle.
//!
//! The input of every subcommand is a UnityFS bundle (`.vrca .unity3d .bundle .bytes .ab`);
//! Unity project text assets are the core `unity` tool's business. A file argument may be `-`
//! to read it from stdin.
//!
//! # Output contract
//!
//! * stdout is data only: with `--json` exactly one JSON document (one trailing newline),
//!   with `--out -` the produced file's bytes. Never anything else.
//! * stderr carries everything human-readable: the result text, reports of what was written,
//!   progress, warnings, logs (`VRCHAT_LOG`), help, and the human error.
//! * The payload is buffered and written once, after all fallible work, so a failure never
//!   leaves a partial document on stdout.
//! * A failure with `--json` prints one `{"error":{...}}` object, with identical bytes, on
//!   stdout and stderr; a caller tells success from failure by the `error` key and the exit
//!   code. Without `--json` errors stay on stderr.
//! * Exit codes: 0 success, 1 "nothing to report" (no command means this today), 2 usage,
//!   3 input, 4 io (writing included), 5 internal. See `README.md`.

mod cli;
mod cmd;
mod diag;
mod error;
mod input;
mod output;

use clap::{CommandFactory, FromArgMatches};
use cli::Out;
use cli::{Cli, Cmd};
use error::{Error, Kind, Result};
use input::Source;
use input::{Format, Stdin};
use output::Payload;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tokio::io::AsyncWriteExt;

/// Where the rewritten bundle goes, checked against the output rules of `--json`.
///
/// `None` means "next to the input", which the command works out once the input is read.
fn bundle_out(out: Option<&Out>, json: bool) -> Result<Option<Out>> {
    match (out, json) {
        (Some(Out::Stdout), true) => Err(Error::usage(
            "--out - puts the rewritten bundle on stdout, where --json needs its document",
            "pass --out <file> or drop --json",
        )),
        (Some(out), _) => Ok(Some(out.clone())),
        (None, _) => Ok(None),
    }
}

/// The new avatar ID, checked before anything is read: a bad one fails the way the library does.
fn checked_id(new_id: &str) -> Result<()> {
    if vrchat_toolkit_vrca::is_avatar_id(new_id) {
        return Ok(());
    }
    Err(Error::new(
        Kind::Input,
        anyhow::anyhow!("not an avatar ID: {new_id}"),
    ))
}

/// Where the produced `.unitypackage` goes, checked against the output rules of `--json`.
fn package_out(out: Option<&Out>, json: bool) -> Result<Out> {
    match (out, json) {
        (Some(Out::File(p)), _) => Ok(Out::File(p.clone())),
        (Some(Out::Stdout), true) => Err(Error::usage(
            "--out - puts the .unitypackage on stdout, where --json needs its document",
            "pass --out <file> or drop --json",
        )),
        (Some(Out::Stdout), false) => Ok(Out::Stdout),
        (None, _) => Ok(Out::File(DEFAULT_PACKAGE.to_owned().into())),
    }
}

/// Where `package` writes when `--out` is not given.
const DEFAULT_PACKAGE: &str = "output.unitypackage";

/// The unpack directory: a directory, never stdout.
fn unpack_out(out: &Path) -> Result<PathBuf> {
    if out == Path::new("-") {
        return Err(Error::usage(
            "--out - asks for a directory on stdout, which is not a file",
            "pass a directory",
        ));
    }
    Ok(out.to_path_buf())
}

/// Read an optional `--shader-map` / `--script-map` input.
async fn map(
    arg: Option<&Path>,
    forced: Option<Format>,
    what: &'static str,
    stdin: &Stdin,
) -> Result<Option<Source>> {
    match arg {
        Some(p) => input::read(p, Format::Json, forced, what, stdin)
            .await
            .map(Some),
        None => Ok(None),
    }
}

/// Split the inputs of `map`: the paths as they were given, and the bytes of an input given
/// as `-` (a `.unitypackage` on stdin).
async fn map_inputs(
    inputs: &[PathBuf],
    forced: Option<Format>,
    stdin: &Stdin,
) -> Result<(Vec<PathBuf>, Option<Vec<u8>>)> {
    let mut paths = Vec::new();
    let mut bytes = None;
    for input in inputs {
        if input == Path::new("-") {
            let source = input::read(input, Format::Package, forced, "the package", stdin).await?;
            bytes = Some(source.bytes);
        } else {
            paths.push(input.clone());
        }
    }
    Ok((paths, bytes))
}

async fn run(cli: &Cli) -> Result<Payload> {
    let forced = cli.as_format;
    let stdin = Stdin::new();
    match &cli.cmd {
        Cmd::Avatar { bundle } => {
            let bundle = input::read(bundle, Format::Bundle, forced, "the bundle", &stdin).await?;
            cmd::avatar::run(&bundle)
        }
        Cmd::AvatarId { bundle } => {
            let bundle = input::read(bundle, Format::Bundle, forced, "the bundle", &stdin).await?;
            cmd::avatar_id::run(&bundle)
        }
        Cmd::SetAvatarId {
            bundle,
            new_id,
            clear,
            out,
            single_block,
        } => {
            // The output rules and the new ID come first: they must fail before stdin is read.
            let out = bundle_out(out.as_ref(), cli.json)?;
            if let Some(new_id) = new_id {
                checked_id(new_id)?;
            }
            let bundle = input::read(bundle, Format::Bundle, forced, "the bundle", &stdin).await?;
            cmd::set_avatar_id::run(cmd::set_avatar_id::Args {
                bundle: &bundle,
                new_id: new_id.as_deref(),
                clear: *clear,
                out: out.as_ref(),
                single_block: *single_block,
            })
            .await
        }
        Cmd::Stats { bundle } => {
            let bundle = input::read(bundle, Format::Bundle, forced, "the bundle", &stdin).await?;
            cmd::stats::run(&bundle)
        }
        #[cfg(feature = "viewer")]
        Cmd::View {
            bundle,
            out,
            width,
            height,
        } => {
            let bundle = input::read(bundle, Format::Bundle, forced, "the bundle", &stdin).await?;
            cmd::view::run(cmd::view::Args {
                bundle: &bundle,
                out: out.as_ref(),
                width: *width,
                height: *height,
            })
        }
        Cmd::Restore {
            bundle,
            out,
            assets_dir,
            shader_map,
            script_map,
        } => {
            // The output rules come first: they must fail before stdin is read.
            let out = package_out(out.as_ref(), cli.json)?;
            let bundle = input::read(bundle, Format::Bundle, forced, "the bundle", &stdin).await?;
            let shader_map = map(shader_map.as_deref(), forced, "the shader map", &stdin).await?;
            let script_map = map(script_map.as_deref(), forced, "the script map", &stdin).await?;
            cmd::restore::run(&cmd::restore::Args {
                bundle: &bundle,
                out: &out,
                assets_dir: assets_dir.as_deref(),
                shader_map: shader_map.as_ref(),
                script_map: script_map.as_ref(),
            })
            .await
        }
        Cmd::PackageRead { file } => {
            let file = input::read(file, Format::Package, forced, "the package", &stdin).await?;
            cmd::package::read(&file)
        }
        Cmd::Map {
            inputs,
            out,
            shader_map,
            script_map,
        } => {
            let (paths, bytes) = map_inputs(inputs, forced, &stdin).await?;
            cmd::map::run(
                &paths,
                Some(out.as_path()),
                shader_map.as_deref(),
                script_map.as_deref(),
                bytes.as_deref(),
            )
            .await
        }
        Cmd::PackageUnpack { file, out } => {
            let dir = unpack_out(out)?;
            let file = input::read(file, Format::Package, forced, "the package", &stdin).await?;
            cmd::package::unpack(&file, &dir).await
        }
    }
}

/// The subcommand named anywhere in a raw command line, else the tool name itself.
///
/// Used before a successful parse: a usage error still reports which subcommand it is about.
fn named_subcommand(command: &clap::Command, raw: &[OsString]) -> String {
    let names: Vec<&str> = command
        .get_subcommands()
        .map(clap::Command::get_name)
        .collect();
    raw.iter()
        .filter_map(|a| a.to_str())
        .find(|a| names.contains(a))
        .map_or_else(|| command.get_name().to_owned(), str::to_owned)
}

/// Parse the command line. `--json` turns colour off, so JSON mode is plain text everywhere.
fn parse(raw: &[OsString], json: bool) -> std::result::Result<Cli, (clap::Error, String)> {
    let mut command = Cli::command();
    if json {
        command = command.color(clap::ColorChoice::Never);
    }
    let name = named_subcommand(&command, raw);
    let argv = std::iter::once(OsString::from("vrchat-toolkit")).chain(raw.iter().cloned());
    match command.try_get_matches_from(argv) {
        Ok(matches) => Cli::from_arg_matches(&matches).map_err(|e| (e, name)),
        Err(e) => Err((e, name)),
    }
}

/// The one line a `--json` failure leaves on stdout: the details are on stderr.
const FAILURE_MARKER: &str = "{\"error\":\"please read stderr\"}";

/// Write one line to stdout and flush it: a failure still has to deliver its marker.
async fn write_marker() {
    let mut out = tokio::io::stdout();
    let _ = out.write_all(FAILURE_MARKER.as_bytes()).await;
    let _ = out.write_all(b"\n").await;
    let _ = out.flush().await;
}

/// The process exit code of a failure kind (2..=5, so it fits a byte).
fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Report a failure and exit: the marker on stdout and the envelope on stderr with `--json`,
/// else `error: ...` on stderr as before.
async fn fail(e: &Error, command: &str, json: bool) -> ExitCode {
    if json {
        let doc = error::envelope(&e.message(), e.kind(), command, e.hint().as_deref());
        write_marker().await;
        eprintln!("{doc}");
    } else {
        eprintln!("error: {}", e.message());
    }
    exit_code(e.kind().exit_code())
}

/// Report a usage failure: clap's text without its `error: ` prefix, plus clap's suggestion.
async fn usage_failure(e: &clap::Error, command: &str) -> ExitCode {
    let text = e.to_string();
    let message = text
        .strip_prefix("error: ")
        .unwrap_or(text.as_str())
        .trim_end();
    let hint = error::usage_hint(e);
    let doc = error::envelope(message, Kind::Usage, command, hint.as_deref());
    write_marker().await;
    eprintln!("{doc}");
    exit_code(Kind::Usage.exit_code())
}

/// Print clap's own text (help, version) on stderr and exit successfully.
///
/// Help is human-readable, so it belongs on stderr with every other human text: stdout stays
/// empty and a caller can always parse stdout as data.
fn human_text(e: &clap::Error) -> ExitCode {
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(e.to_string().as_bytes());
    let _ = err.flush();
    ExitCode::SUCCESS
}

/// Handle a clap failure: help and version as human text on stderr, a usage error as `error:`
/// (or the envelope with `--json`).
async fn parse_failure(e: &clap::Error, command: &str, json: bool) -> ExitCode {
    use clap::error::ErrorKind;
    match e.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => human_text(e),
        _ if json => usage_failure(e, command).await,
        _ => {
            let _ = e.print();
            exit_code(e.exit_code())
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
    let json = raw.iter().any(|a| a == "--json");
    let cli = match parse(&raw, json) {
        Ok(cli) => cli,
        Err((e, command)) => return parse_failure(&e, &command, json).await,
    };
    let (json, command) = (cli.json, cli.cmd.name());
    let payload = match run(&cli).await {
        Ok(p) => p,
        Err(e) => return fail(&e, command, json).await,
    };
    match output::emit(payload, json).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e, command, json).await,
    }
}
