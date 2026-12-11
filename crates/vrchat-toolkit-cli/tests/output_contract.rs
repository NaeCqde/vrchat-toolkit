//! The output contract: stdout is data only, every human text is on stderr.
//!
//! * stdout: exactly one JSON document with `--json`, the produced file's bytes with `--out -`,
//!   and nothing else ever.
//! * stderr: the human result, the report of what was written, progress, logs, help, and the
//!   human error.
//!
//! The runs that need the sample bundle are skipped when it is not on the machine. Exporting is
//! the slow part, so the one `.unitypackage` these tests read is built once per test binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use vrchat_toolkit_vrca::fixtures::{avatar_bundle, NEW, OLD};

/// The sample avatar bundle the end-to-end runs use.
const SAMPLE_B: &str = "/tmp/sm4task/sample_b.bundle";

/// Path of the `vrchat-toolkit` binary cargo built for this test.
fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_vrchat-toolkit"))
}

/// Whether the sample bundle is there; the runs that need it return early (with a note) when not.
fn sample() -> bool {
    let present = Path::new(SAMPLE_B).is_file();
    if !present {
        eprintln!("skipping: {SAMPLE_B} is missing");
    }
    present
}

/// Run the binary.
fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().expect("run vrchat")
}

/// The stderr text of a run.
fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A fresh scratch directory under the system temp dir.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vrchat-contract-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A `.unitypackage` built once, for the runs that only read one.
///
/// Building it is also the `restore` case of
/// [`every_subcommand_keeps_stdout_empty_without_json`], so its own stdout is checked here.
fn package_file() -> &'static Path {
    static PKG: OnceLock<PathBuf> = OnceLock::new();
    PKG.get_or_init(|| {
        let dir = scratch("shared");
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let pkg = dir.join("b.unitypackage");
        let out = run(&["restore", SAMPLE_B, "--out", pkg.to_str().expect("utf-8")]);
        assert!(
            out.status.success(),
            "building the package: {}",
            stderr(&out)
        );
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stdout.is_empty(), "the export put bytes on stdout");
        assert!(!out.stderr.is_empty(), "the export reported nothing");
        pkg
    })
}

/// Every subcommand prints its human text on stderr and leaves stdout empty.
#[test]
fn every_subcommand_keeps_stdout_empty_without_json() {
    if !sample() {
        return;
    }
    let pkg = package_file().to_path_buf();
    let pkg_s = pkg.to_str().expect("utf-8 path");
    let dir = scratch("quiet");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let unpacked = dir.join("unpacked");
    let unpacked_s = unpacked.to_str().expect("utf-8 path");
    let runs = [
        vec!["avatar", SAMPLE_B],
        vec!["package-read", pkg_s],
        vec!["package-unpack", pkg_s, "--out", unpacked_s],
    ];
    for args in runs {
        let out = run(&args);
        assert!(out.status.success(), "vrchat {args:?}: {}", stderr(&out));
        assert_eq!(out.status.code(), Some(0));
        assert!(
            out.stdout.is_empty(),
            "vrchat {args:?} put {} bytes on stdout",
            out.stdout.len()
        );
        assert!(
            !out.stderr.is_empty(),
            "vrchat {args:?} printed nothing human-readable at all"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--json` is accepted on either side of the subcommand and is the whole of stdout.
#[test]
fn the_json_document_is_the_only_thing_on_stdout() {
    if !sample() {
        return;
    }
    for args in [
        vec!["avatar", SAMPLE_B, "--json"],
        vec!["--json", "avatar", SAMPLE_B],
    ] {
        let out = run(&args);
        assert!(out.status.success(), "vrchat {args:?}: {}", stderr(&out));
        assert_eq!(out.status.code(), Some(0));
        let text = String::from_utf8(out.stdout.clone()).expect("utf-8 stdout");
        assert!(text.ends_with('\n'), "a document ends with one newline");
        assert_eq!(text.lines().count(), 1, "one document, not several lines");
        let doc: serde_json::Value = serde_json::from_str(&text).expect("one JSON document");
        assert_eq!(doc["avatarCount"], 1);
        assert!(
            out.stderr.is_empty(),
            "--json leaves stderr quiet: {}",
            stderr(&out)
        );
    }
}

/// `--out -` is the one case where a human-mode run owns stdout: with the file itself.
#[test]
fn out_dash_puts_the_file_bytes_on_stdout() {
    if !sample() {
        return;
    }
    let out = run(&["restore", SAMPLE_B, "--out", "-"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        out.stdout.starts_with(&[0x1f, 0x8b]),
        "the payload is the gzip archive"
    );
    assert!(out.stdout.len() > 1024, "the whole archive is there");
    assert!(
        stderr(&out).contains("wrote "),
        "the report is on stderr: {}",
        stderr(&out)
    );
    let both = run(&["restore", SAMPLE_B, "--out", "-", "--json"]);
    assert_eq!(both.status.code(), Some(2), "both cannot own stdout");
}

/// `avatar-id` and `set-avatar-id` follow the same contract, on a bundle built from the library's
/// fixtures (so this run never needs the sample bundle).
#[test]
fn the_avatar_id_commands_keep_the_contract() {
    let dir = scratch("avatar-id");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let bundle = dir.join("old.vrca");
    std::fs::write(&bundle, avatar_bundle()).expect("fixture bundle");
    let bundle_s = bundle.to_str().expect("utf-8 path").to_owned();

    // Human mode: the ID and the platform on stderr, nothing at all on stdout.
    let out = run(&["avatar-id", &bundle_s]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(out.stdout.is_empty(), "stdout: {:?}", out.stdout);
    assert!(stderr(&out).contains(OLD), "{}", stderr(&out));

    // `--json`: one document, one line, and a quiet stderr.
    let out = run(&["--json", "avatar-id", &bundle_s]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = String::from_utf8(out.stdout.clone()).expect("utf-8 stdout");
    assert!(text.ends_with('\n'), "a document ends with one newline");
    assert_eq!(text.lines().count(), 1, "one document, not several lines");
    let doc: serde_json::Value = serde_json::from_str(&text).expect("one JSON document");
    assert_eq!(doc["bundle"], bundle_s);
    assert_eq!(doc["avatarId"], OLD);
    assert!(out.stderr.is_empty(), "--json leaves stderr quiet");

    // `set-avatar-id` writes next to the input and says what it replaced, on stderr.
    let out = run(&["set-avatar-id", &bundle_s, NEW]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(out.stdout.is_empty(), "stdout: {:?}", out.stdout);
    let report = stderr(&out);
    assert!(report.contains(OLD) && report.contains(NEW), "{report}");
    assert!(report.contains("CAB-"), "{report}");

    // `--out -` puts the rewritten bundle on stdout, with the report on stderr, and never with `--json`.
    let out = run(&["set-avatar-id", &bundle_s, NEW, "--out", "-"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        out.stdout.starts_with(b"UnityFS\0"),
        "the payload is a bundle"
    );
    assert!(
        stderr(&out).contains("wrote the bundle to stdout"),
        "{}",
        stderr(&out)
    );
    let both = run(&["set-avatar-id", &bundle_s, NEW, "--out", "-", "--json"]);
    assert_eq!(both.status.code(), Some(2), "both cannot own stdout");
    assert_eq!(
        String::from_utf8_lossy(&both.stdout),
        "{\"error\":\"please read stderr\"}\n"
    );
    let doc: serde_json::Value =
        serde_json::from_slice(&both.stderr).expect("the envelope is one JSON document");
    assert_eq!(doc["error"]["kind"], "usage");
    assert_eq!(doc["error"]["command"], "set-avatar-id");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Help and version are human text like everything else.
#[test]
fn help_and_version_go_to_stderr() {
    for args in [vec!["--help"], vec!["avatar", "--help"], vec!["--version"]] {
        let out = run(&args);
        assert!(out.status.success(), "vrchat {args:?}");
        assert!(out.stdout.is_empty(), "vrchat {args:?} wrote to stdout");
        assert!(
            !out.stderr.is_empty(),
            "vrchat {args:?} told the user nothing"
        );
    }
}

/// A `--json` failure: the marker alone on stdout, the envelope on stderr.
#[test]
fn a_json_failure_marks_stdout_and_explains_on_stderr() {
    let out = run(&["avatar", "/nonexistent/bundle.vrca", "--json"]);
    assert_eq!(out.status.code(), Some(3), "an input failure exits 3");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "{\"error\":\"please read stderr\"}\n"
    );
    let doc: serde_json::Value =
        serde_json::from_slice(&out.stderr).expect("the envelope is one JSON document");
    assert_eq!(doc["error"]["kind"], "input");
    assert_eq!(doc["error"]["command"], "avatar");
    let message = doc["error"]["message"].as_str().expect("message");
    assert!(message.contains("/nonexistent/bundle.vrca"), "{message}");
}

/// A human failure: stdout stays empty and the message stays as it was.
#[test]
fn a_human_failure_leaves_stdout_empty() {
    let out = run(&["avatar", "/nonexistent/bundle.vrca"]);
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty());
    assert!(stderr(&out).starts_with("error: "), "{}", stderr(&out));
}

/// A bad command line exits 2, with `error: ` or the envelope.
#[test]
fn a_usage_failure_exits_two() {
    if !sample() {
        return;
    }
    let out = run(&["avatar", SAMPLE_B, "--nope"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(stderr(&out).starts_with("error: "), "{}", stderr(&out));
    let json = run(&["avatar", SAMPLE_B, "--nope", "--json"]);
    assert_eq!(json.status.code(), Some(2));
    let doc: serde_json::Value = serde_json::from_slice(&json.stderr).expect("JSON envelope");
    assert_eq!(doc["error"]["kind"], "usage");
    assert_eq!(doc["error"]["command"], "avatar");
}

/// The log level changes stderr and never stdout.
#[test]
fn the_log_level_never_reaches_stdout() {
    if !sample() {
        return;
    }
    let quiet = run(&["avatar", SAMPLE_B]);
    let loud = Command::new(bin())
        .args(["avatar", SAMPLE_B])
        .env("VRCHAT_LOG", "debug")
        .output()
        .expect("run vrchat");
    assert!(quiet.status.success() && loud.status.success());
    assert!(
        quiet.stdout.is_empty() && loud.stdout.is_empty(),
        "logging must not touch stdout"
    );
    assert_eq!(loud.stdout, quiet.stdout, "stdout is byte-identical");
    let log = stderr(&loud);
    assert!(
        log.contains("[debug]"),
        "the debug lines are on stderr: {log}"
    );
    assert!(log.contains("read "), "the run says what it read: {log}");
}

/// No run puts a log-shaped or report-shaped line on stdout.
#[test]
fn stdout_never_holds_a_log_shaped_line() {
    if !sample() {
        return;
    }
    let pkg = package_file().to_path_buf();
    let pkg_s = pkg.to_str().expect("utf-8 path");
    let cases = [
        vec!["avatar", SAMPLE_B],
        vec!["avatar", SAMPLE_B, "--json"],
        vec!["package-read", pkg_s],
        vec!["package-read", pkg_s, "--json"],
    ];
    let shapes = [
        "[debug]",
        "[info]",
        "[warn]",
        "[error]",
        "wrote ",
        "processed ",
    ];
    for args in cases {
        let out = Command::new(bin())
            .args(&args)
            .env("VRCHAT_LOG", "debug")
            .output()
            .expect("run vrchat");
        assert!(out.status.success(), "vrchat {args:?}: {}", stderr(&out));
        let text = String::from_utf8_lossy(&out.stdout);
        for shape in shapes {
            assert!(
                !text.contains(shape),
                "vrchat {args:?} put {shape:?} on stdout: {text}"
            );
        }
        if !args.contains(&"--json") {
            assert!(
                out.stdout.is_empty(),
                "vrchat {args:?} put {text} on stdout"
            );
        }
    }
}
