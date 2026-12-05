# vrchat-toolkit

English | [日本語](README.md)

A Rust workspace that reads VRChat avatar bundles and builds `.unitypackage` files. The `vrchat-toolkit` command inspects a bundle's rigs and exports the bundle as a `.unitypackage` a Unity project can import.

## Crates

| Crate | Kind | What it holds |
|---|---|---|
| `crates/vrchat-toolkit-cli` | binary `vrchat-toolkit` | `avatar`, `restore`, `map`, `package-read`, `package-unpack` |
| `crates/vrchat-toolkit-restore` | library | `unity-asset-restore`'s tables with VRChat's SDK scripts and `VRChat/*` shaders merged in |
| `crates/vrchat-toolkit-api` | library | `reqwest-toolkit` with VRChat's defaults (base URL and `User-Agent`) on top |

`vrchat-toolkit-api` has no command yet; these five are the whole subcommand surface.

## Dependencies

The `unity-asset` crates are git dependencies (`git = "https://github.com/NaeCqde/unity-asset"`, `branch = "main"`; the revision used is pinned in `Cargo.lock`):

- `unity-asset-io`, `unity-asset-model`, `unity-asset-package`, `unity-textures`, `unity-yaml`, `unity-yaml-bridge`
- `unity-asset-rig`, and `unity-asset-restore` (with `features = ["export"]`)

External crates:

- `anyhow` 1.0, `clap` 4.6 (derive), `serde` 1.0, `serde_json` 1.0
- `reqwest-toolkit` (git) — the HTTP, the retries and the 429 waits
- `tokio` 1.54 — the waits in `vrchat-toolkit-api`, the file IO in the CLI

## Commands

`--json` and `--as <bundle|package|json>` are global: `vrchat --json avatar B` and `vrchat-toolkit avatar B --json` are the same command. `--as` names the format of a stdin or extensionless input when its content cannot be sniffed.

| Command | What it does |
|---|---|
| `vrchat-toolkit avatar <bundle>` | resolves each avatar's humanoid bones and `m_TOS` |
| `vrchat-toolkit restore <bundle> [--out FILE] [--assets-dir [DIR]] [--shader-map JSON] [--script-map JSON]` | writes the `.unitypackage` (default `output.unitypackage`); with `--assets-dir` it also writes the project tree (bare flag: `output`), and the names it could not resolve go to stderr |
| `vrchat-toolkit map <INPUTS>... [--out DIR] [--shader-map JSON] [--script-map JSON]` | write the two tables, scanned from a project folder (`Assets` or above), a `.unitypackage` or a `.zip` (`-` reads a package from stdin) |
| `vrchat-toolkit package-read <file>` | lists the entries and the structural problems of a package |
| `vrchat-toolkit package-unpack <file> [--out DIR]` | extracts to `DIR/<guid>/{asset,asset.meta,pathname,preview.png}` (default `output`) |

An input is a bundle (`.vrca`, `.unity3d`, `.bundle`, `.bytes`, `.ab`), a `.unitypackage` or a JSON reference map. `-` reads stdin. Without `--out` a command writes `output.<ext>` for a file and `output/` for a directory; `--out -` streams to stdout (not with `--json`).

### What `restore` writes

- one `.prefab` per root Transform
- `.mat`, `.anim`, `.controller`, `.mask`
- Mesh, Avatar and ScriptableObject as `.asset`
- Texture2D as `.png` (8-bit RGBA) with a `TextureImporter`
- AudioClip as `.ogg`, `.wav`, `.mp3` or `.aac` in its own container, with an `AudioImporter`; `.fsb` is written too, but Unity cannot import it
- RenderTexture as `.renderTexture` with a `NativeFormatImporter`
- Cubemap as six PNGs (one per face) plus `<name>.json`; Unity cannot import a cubemap from images, so only the pixels and the face order survive
- the folders `Assets/<bundle name>` and `Assets/<bundle name>/<Class>`

A pathname is `Assets/<bundle name>/<Class>/<name or path id>.<ext>`. A GUID is `sha256(bundle name, class, path id)` shaped like a v4 GUID. Both are deterministic: the same input gives the same values.

### Unity's own layout

A bundle's type tree is the runtime layout: it lacks the editor header and `serializedVersion`, and carries runtime-only fields. Unity may load such a document as an empty asset, so the `shape` module rewrites it in the key order Unity 2022.3 writes. The classes are Mesh, GameObject, Transform, SkinnedMeshRenderer, MeshRenderer, MeshFilter and Animator. The order is taken from `refmesh.asset` and `refprefab.prefab`, both saved by Unity itself.

### Writing a Unity project (`restore`)

`vrchat-toolkit restore B.vrca` writes `output.unitypackage`; `--out` moves it.

- `--assets-dir [DIR]` also writes a project tree (`DIR/Assets/...`, default `output`).
- The bundled shader and script tables are used as they are, so no map has to be passed; `--shader-map` and `--script-map` layer over them.
- The last lines on stderr list the **shader and script names the tables could not resolve**, with their reference counts.

### References and the report

Every `PPtr` becomes `{fileID, guid, type}` towards the asset its target landed in. A reference that cannot be wired is kept in the report, never dropped silently.

The shader and script tables used by default hold 316 shaders and 72 scripts (`unity-asset-restore`'s tables with VRChat's rows merged in). Tables passed with `--shader-map` and `--script-map` are layered over them.

`package --json` returns the report as one JSON document with the keys `bundleName`, `pathnameScheme`, `totals`, `classes`, `assets`, `references`, `rejected` and `unresolved`. `unresolved` holds `missingShader`, `unresolvedScript` and `droppedReference`.

## Output contract

**stdout carries data only**: one JSON document with `--json`, or the produced file's bytes with `package --out -`. Nothing else. Everything human-readable goes to stderr: result summaries, reports of what was written, progress, warnings, logs, `--help`, `--version` and error messages.

A command that only reports leaves stdout empty without `--json`. `--help` and `--version` go to stderr and exit 0.

### Failure

A failure with `--json` writes one line `{"error":"please read stderr"}` on stdout, and one object of this shape on stderr:

```json
{"error":{"message":"reading /nope/b.vrca: No such file or directory","kind":"input","command":"avatar","hint":"check the input path"}}
```

`message` is the same text the human form prints after `error: `. `hint` appears only when there is a suggestion. Without `--json` the failure is `error: <message>` on stderr.

### Diagnostics

`VRCHAT_LOG` sets the log level: `off`, `error`, `warn` (the default), `info`, `debug` (`trace` counts as `debug`). Log lines read `[level] ...` and go to stderr.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | nothing to report (reserved; no command returns it today) |
| 2 | usage: a bad command line (`kind: "usage"`) |
| 3 | input: unreadable, unparsable or not understood (`kind: "input"`) |
| 4 | output: a file or stream could not be written (`kind: "write"` / `"io"`) |
| 5 | internal: a bug in the tool (`kind: "internal"`) |

## Libraries

### unity-asset-rig (`unity-asset`)

It lives in `crates/unity-asset-rig` of `unity-asset`. `resolve_humanoid(&Avatar, &Scene, root: Option<usize>)` returns `HumanoidBinding { human_name, bone_name, node }`. When several nodes share a bone name, the one whose parent matches the name in `m_HumanDescription.m_Skeleton` wins. `resolve_skeleton(&Avatar, &Scene, root: Option<usize>)` returns `SkeletonBinding { hash, path, node }` by looking each `m_TOS` path up as an animation path.

### unity-asset-restore (`unity-asset`, was `unity-export`)

It lives in `crates/unity-asset-restore` of `unity-asset`. Its API sits behind the `export` feature (`json`, `trivial` and `tables` too) and is off by default. `export(&Bundle, bundle_name: &str, &Options) -> Result<Exported>` is the entry point of one export. `Options` holds the shader and script tables (`RefMap`). `Exported` holds `package` (ready for `Package::write`) and `report`.

### vrchat-toolkit-api

`reqwest-toolkit` (its own repository) re-exported, with VRChat's defaults added. `vrchat_toolkit_api::builder()` returns a `ClientBuilder` whose `base_url` is `https://api.vrchat.cloud/api/1` and whose `User-Agent` is `vrchat-toolkit/<version>`; `vrchat_toolkit_api::Client::builder()` is the general builder without a base URL.

The client itself lives in `reqwest-toolkit`. A `Client` is one session (its cookie and headers), one retry policy and one request interval. Requests are built with `client.get/post/put/patch/delete(path)`, given `.query()`, `.header()`, `.json()`, `.form()`, `.body()` or `.timeout()`, and sent with `.send().await`. A response has `status`, `headers` and `body`, and offers `.text()` and `.json::<T>()`.

- a 429 is waited out with `Retry-After` (plus a 5-second margin by default) or `rate_limit_wait`, up to `rate_limit_tries` waits
- a 5xx or a communication error is retried with an exponential backoff (500 ms doubling, capped at 30 s, with jitter) up to `max_attempts` attempts
- a 401 calls the `on_unauthorized` hook once per request, then sends the request again; `Unauthorized::Caller` leaves it to the caller instead, and requests answered 401 at the same time share one login
- `on_unauthorized_for([...], hook)` limits the hook to the named hosts
- every wait goes through `Clock`, so a test measures the waits without waiting

The defaults are `https://api.vrchat.cloud/api/1` for `base_url`, `vrchat-toolkit/<version>` for `User-Agent`, 30 s to connect, 60 s of read timeout and no request interval (0). The cookie and the headers are only sent to the origin of the base URL, and redirects are not followed.

The endpoints an avatar upload needs have a method each on the extension trait `VrchatApi` (`use vrchat_toolkit_api::VrchatApi;`) and a serde type in `types`: `current_user()`, `verify_totp(code)` / `verify_email_otp(code)`, `avatars(&AvatarQuery)`, `avatar(id)`, `create_avatar` / `update_avatar` / `delete_avatar`, `create_file` / `file` / `create_file_version`, `start_*_version` / `finish_*_version`, `file_download_url` and `delete_file`. Anything but a 2xx is an `Error::Api` / `Error::Unauthorized` that carries the status and the body.

`upload_file` and `upload_path` put those pieces together and upload a file in one call. The content arrives as a stream (`futures_core::Stream<Item = Result<Bytes, E>>`) and the whole of it is never held: at most the part being sent. The source (`Source<'_, S> = &mut dyn FnMut() -> S`) is called twice, because the MD5 has to be known before the version is created; the second pass is hashed as it is sent and compared with the first, and bytes that differ are an `UploadError::Stream` (nothing is finished). `part_size` 0 sends everything in one PUT; otherwise the content is cut into `part_size` chunks with `?partNumber=`, and their ETags go to `finish` (no body when there were no parts). The signature is uploaded only when the version waits for one. `upload_path` reads the file through `tokio::fs`, 64 KiB at a time. A failure is an `UploadError`: the stream failed, an ETag is missing, the version is not waiting, or the API answered with an `Error`.

Limits: the real API has not been called yet (the tests use a fake server on `127.0.0.1`). The VRChat signature itself is made by the caller. There is no paging, and the types only cover the fields an upload reads and writes; anything else is `Response::json::<T>()` in the caller.

## Build and test

Check `unity-asset` out next to this repository first.

```sh
cargo build --release
cargo test  --release
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

There are 50 tests, and 13 more for `upload_file` / `upload_path`. A test that needs a sample bundle skips itself when `/tmp/sm4task/sample_a.bundle` and `/tmp/sm4task/sample_b.bundle` are missing.

Release builds use `lto = true` and `codegen-units = 1`.

## CI

- `ci.yml`: on every push and pull request, tests on Windows, macOS and Linux, then builds four platforms (Linux x86_64, Linux aarch64, Windows x86_64, macOS arm64)
- `release.yml`: a `v*` tag or a manual run releases that tag; a push to `main` updates `latest`. The artifacts are macOS arm64, Windows x86_64 and Linux x86_64; the macOS one is self-signed and each file gets a `.sha256`
- `security.yml`: the weekly security maintenance

`ci.yml` and `release.yml` both check this repository and `NaeCqde/unity-asset` out side by side before running cargo.
