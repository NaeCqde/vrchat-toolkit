//! End-to-end checks of the `vrchat-toolkit` binary against the sample bundle in `/tmp/sm4task`.
//!
//! stdout/stderr discipline itself is checked in `output_contract.rs`.

use std::path::PathBuf;
use std::process::Command;
use vrchat_toolkit_vrca::fixtures::{
    android_avatar_bundle, avatar_bundle, unity6_avatar_bundle, NEW, OLD,
};

const SAMPLE_B: &str = "/tmp/sm4task/sample_b.bundle";

/// Path of the `vrchat-toolkit` binary cargo built for this test.
fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_vrchat-toolkit"))
}

/// Run the binary and parse its single JSON line.
fn json_of(args: &[&str]) -> serde_json::Value {
    let out = Command::new(bin()).args(args).output().expect("run vrchat");
    assert!(
        out.status.success(),
        "vrchat {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("one JSON document")
}

/// Whether the sample bundle is there; a test that needs it returns early (with a note) when not.
fn sample() -> bool {
    let present = std::path::Path::new(SAMPLE_B).is_file();
    if !present {
        eprintln!("skipping: {SAMPLE_B} is missing");
    }
    present
}

/// A fresh scratch directory under the system temp dir.
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vrchat-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn avatar_resolves_every_humanoid_bone() {
    if !sample() {
        return;
    }
    let a = json_of(&["avatar", SAMPLE_B, "--json"]);
    assert_eq!(a["avatarCount"], 1);
    assert_eq!(a["avatars"][0]["humanBoneCount"], 53);
    assert_eq!(a["avatars"][0]["resolvedHumanBones"], 53);
    assert!(a["avatars"][0]["tosResolved"].as_u64().expect("tos") > 0);
}

#[test]
fn package_read_and_unpack_agree_with_restore() {
    if !sample() {
        return;
    }
    let dir = temp_dir("package");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let file = dir.join("b.unitypackage");
    let file_s = file.to_str().expect("utf-8 path");
    let assets = dir.join("project");
    let manifest = json_of(&[
        "restore",
        SAMPLE_B,
        "--out",
        file_s,
        "--assets-dir",
        assets.to_str().expect("utf-8 path"),
        "--json",
    ]);
    let entries = manifest["archive"]["entries"].as_u64().expect("entries");
    assert_eq!(manifest["totals"]["assets"].as_u64(), Some(entries));
    assert!(assets.join("Assets/sample_b").is_dir());
    let read = json_of(&["package-read", file_s, "--json"]);
    assert_eq!(
        read["entries"].as_array().expect("entries").len() as u64,
        entries
    );
    assert!(read["problems"].as_array().expect("problems").is_empty());
    let out = dir.join("unpacked");
    let r = Command::new(bin())
        .args([
            "package-unpack",
            file_s,
            "--out",
            out.to_str().expect("utf-8"),
        ])
        .output()
        .expect("run vrchat");
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(
        std::fs::read_dir(&out).expect("out dir").count() as u64,
        entries
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A bundle built from the library's fixtures, in a fresh scratch directory.
fn fixture(tag: &str, bundle: Vec<u8>) -> (PathBuf, PathBuf) {
    let dir = temp_dir(tag);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let file = dir.join("sample.vrca");
    std::fs::write(&file, bundle).expect("fixture bundle");
    (dir, file)
}

#[test]
fn avatar_id_reads_the_id_and_the_platform_off_a_bundle() {
    let (dir, file) = fixture("avatar-id", android_avatar_bundle());
    let path = file.to_str().expect("utf-8 path");
    let doc = json_of(&["avatar-id", path, "--json"]);
    assert_eq!(doc["avatarId"], OLD);
    assert_eq!(doc["platform"], "android");
    // The plain fixture carries no serialized-file header, so it names no platform.
    std::fs::write(&file, avatar_bundle()).expect("fixture bundle");
    let doc = json_of(&["avatar-id", path, "--json"]);
    assert_eq!(doc["avatarId"], OLD);
    assert!(
        doc["platform"].is_null(),
        "platform was {}",
        doc["platform"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_avatar_id_writes_a_bundle_that_reads_back_with_the_new_id() {
    let (dir, file) = fixture("set-avatar-id", avatar_bundle());
    let path = file.to_str().expect("utf-8 path");
    let doc = json_of(&["set-avatar-id", path, NEW, "--json"]);
    assert_eq!(doc["oldId"], OLD);
    assert_eq!(doc["newId"], NEW);
    assert_eq!(doc["idReplacements"], 2);
    assert_eq!(doc["cabReplacements"], 6);
    assert_eq!(doc["buildNumber"], "8164329042");
    let written = PathBuf::from(doc["out"].as_str().expect("out path"));
    assert_eq!(written.parent(), Some(dir.as_path()));
    assert_eq!(
        written.file_name().expect("name").to_str().expect("utf-8"),
        format!("{NEW}.vrca")
    );
    assert!(written.is_file(), "{} was not written", written.display());

    // An existing file is never overwritten: the next run goes to `<new-id> (2).vrca`.
    let again = json_of(&["set-avatar-id", path, NEW, "--json"]);
    let second = PathBuf::from(again["out"].as_str().expect("out path"));
    assert_eq!(
        second.file_name().expect("name").to_str().expect("utf-8"),
        format!("{NEW} (2).vrca")
    );

    let read = json_of(&["avatar-id", written.to_str().expect("utf-8"), "--json"]);
    assert_eq!(read["avatarId"], NEW);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_avatar_id_rewrites_a_unity6_bundle_that_reads_back() {
    // Unity 6 (6000.0) keeps the block table at the end of the file: the written bundle has to be
    // one the tool can read again, which is what the rewrite used to break.
    let (dir, file) = fixture("set-avatar-id-unity6", unity6_avatar_bundle());
    let path = file.to_str().expect("utf-8 path");
    let doc = json_of(&["set-avatar-id", path, NEW, "--json"]);
    assert_eq!(doc["oldId"], OLD);
    assert_eq!(doc["newId"], NEW);
    let written = PathBuf::from(doc["out"].as_str().expect("out path"));
    assert!(written.is_file(), "{} was not written", written.display());

    let read = json_of(&["avatar-id", written.to_str().expect("utf-8"), "--json"]);
    assert_eq!(read["avatarId"], NEW);
    assert_eq!(read["platform"], "windows");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_avatar_id_clear_takes_the_id_out_and_putting_it_back_returns_the_bundle() {
    let (dir, file) = fixture("set-avatar-id-clear", avatar_bundle());
    let path = file.to_str().expect("utf-8 path");
    let doc = json_of(&["set-avatar-id", path, "--clear", "--json"]);
    assert_eq!(doc["oldId"], OLD);
    assert_eq!(doc["cleared"], true);
    let written = PathBuf::from(doc["out"].as_str().expect("out path"));
    assert!(
        written
            .file_name()
            .expect("name")
            .to_string_lossy()
            .starts_with("sample-noid"),
        "{}",
        written.display()
    );

    // The ID is gone as far as the tool is concerned.
    let read = json_of(&["avatar-id", written.to_str().expect("utf-8"), "--json"]);
    assert_eq!(read["avatarId"], serde_json::Value::Null);

    // Writing the ID back gives a bundle whose ID reads as it did: clearing is reversible.
    let back = json_of(&[
        "set-avatar-id",
        written.to_str().expect("utf-8"),
        OLD,
        "--json",
    ]);
    assert_eq!(back["newId"], OLD);
    assert_eq!(back["cleared"], false);
    let back_path = PathBuf::from(back["out"].as_str().expect("out path"));
    let restored = json_of(&["avatar-id", back_path.to_str().expect("utf-8"), "--json"]);
    assert_eq!(restored["avatarId"], OLD);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A new ID that is not one fails before the input is read, so a missing bundle never gets the blame.
#[test]
fn a_malformed_new_id_exits_three_with_the_library_message() {
    let out = Command::new(bin())
        .args(["set-avatar-id", "/nonexistent/bundle.vrca", "nope"])
        .output()
        .expect("run vrchat");
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("not an avatar ID: nope"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_missing_input_exits_non_zero() {
    let out = Command::new(bin())
        .args(["avatar", "/nonexistent/bundle.vrca", "--json"])
        .output()
        .expect("run vrchat");
    assert!(!out.status.success());
    let doc: serde_json::Value =
        serde_json::from_slice(&out.stderr).expect("the failure envelope is one document");
    assert_eq!(doc["error"]["kind"], "input");
}

/// `restore` writes `output.unitypackage` when `--out` is absent, and the shipped tables
/// resolve most shader and script names on their own.
#[test]
fn restore_writes_output_unitypackage_by_default() {
    if !sample() {
        return;
    }
    let dir = temp_dir("package-default");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let out = Command::new(bin())
        .args(["--json", "restore", SAMPLE_B])
        .current_dir(&dir)
        .output()
        .expect("run vrchat");
    assert!(
        out.status.success(),
        "vrchat-toolkit restore failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    let package = dir.join("output.unitypackage");
    assert!(package.is_file(), "{} was not written", package.display());
    assert_eq!(doc["archive"]["path"], "output.unitypackage");
    assert!(doc["totals"]["assets"].as_u64().unwrap_or(0) > 0);
    assert!(doc["unresolved"]["missingShader"].is_array());
}

/// `--assets-dir` also writes the project tree, and bare `--assets-dir` writes it to `output/`.
#[test]
fn restore_writes_the_project_tree_only_with_assets_dir() {
    if !sample() {
        return;
    }
    let dir = temp_dir("package-tree");
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let out = Command::new(bin())
        .args(["--json", "restore", SAMPLE_B, "--assets-dir"])
        .current_dir(&dir)
        .output()
        .expect("run vrchat");
    assert!(
        out.status.success(),
        "vrchat-toolkit restore failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert!(dir.join("output.unitypackage").is_file());
    assert!(
        doc["projectDir"]["path"] == "output",
        "projectDir was {}",
        doc["projectDir"]
    );
    assert!(out.stderr.is_empty() || !String::from_utf8_lossy(&out.stderr).contains("panicked"));
}

/// `map` scans a project folder and writes the two tables, starting from the shipped rows.
#[test]
fn map_collects_a_shader_and_a_script_from_a_project_folder() {
    let dir = temp_dir("map-project");
    let assets = dir.join("Assets");
    std::fs::create_dir_all(&assets).expect("create Assets");
    std::fs::write(assets.join("Toon.shader"), "Shader \"Test/Toon\" {\n}\n").expect("shader");
    std::fs::write(
        assets.join("Toon.shader.meta"),
        "fileFormatVersion: 2\nguid: 0123456789abcdef0123456789abcdef\n",
    )
    .expect("shader meta");
    std::fs::write(
        assets.join("Extra.cs"),
        "namespace Test {\n  public class Extra {}\n}\n",
    )
    .expect("script");
    std::fs::write(
        assets.join("Extra.cs.meta"),
        "fileFormatVersion: 2\nguid: fedcba9876543210fedcba9876543210\n",
    )
    .expect("script meta");

    let out = dir.join("tables");
    let dir_text = dir.display().to_string();
    let out_text = out.display().to_string();
    let report = json_of(&["map", &dir_text, "--out", &out_text, "--json"]);
    assert_eq!(report["inputs"][0]["kind"], "folder");
    assert_eq!(report["inputs"][0]["shaders"], 1);
    assert_eq!(report["inputs"][0]["scripts"], 1);
    // The shipped rows stay, and the scanned ones come after them.
    assert!(report["shaderMap"]["count"].as_u64().unwrap() > 1);
    assert!(report["scriptMap"]["count"].as_u64().unwrap() > 1);

    let shaders = std::fs::read_to_string(out.join("shader-map.json")).expect("shader map");
    assert!(
        shaders.contains(
            "\"Test/Toon\": {\"guid\": \"0123456789abcdef0123456789abcdef\", \"fileID\": 4800000}"
        ),
        "the scanned shader names the project's guid: {shaders}"
    );
    let scripts = std::fs::read_to_string(out.join("script-map.json")).expect("script map");
    assert!(
        scripts.contains("\"Test.Extra\": {\"guid\": \"fedcba9876543210fedcba9876543210\", \"fileID\": 11500000}"),
        "the scanned script names the project's guid: {scripts}"
    );
}
