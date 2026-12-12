# vrchat-toolkit

English | [日本語](README.md)

A Rust workspace that reads VRChat avatar bundles, builds `.unitypackage` files and draws them in 3D. The `vrchat-toolkit` command inspects a bundle's rigs, exports the bundle as a `.unitypackage` a Unity project can import, and renders a snapshot of it. Neither Unity nor the VRChat SDK is needed.

## Crates

| Crate | Kind | What it holds |
|---|---|---|
| `crates/vrchat-toolkit-cli` | binary `vrchat-toolkit` | `avatar`, `stats`, `avatar-id`, `set-avatar-id`, `view`, `restore`, `map`, `package-read`, `package-unpack` |
| `crates/vrchat-toolkit-restore` | library | `unity-asset-restore`'s tables with VRChat's SDK scripts and `VRChat/*` shaders merged in |
| `crates/vrchat-toolkit-viewer` | library | the software renderer that draws a bundle: a Z-buffered rasterizer, PNG snapshots, an interactive `egui` window |
| `crates/vrchat-toolkit-api` | library | `reqwest-toolkit` with VRChat's defaults (base URL and `User-Agent`) on top; the upload endpoints it serves are typed (`VrchatApi`) |
| `crates/vrchat-toolkit-vrca` | library | the avatar ID inside a bundle: read it, and rewrite it with the `CAB-` name that follows; holds the bundle container (block compression and layout) too |
| `crates/vrchat-toolkit-vrc` | library | reads VRChat expressions menus (`VRCExpressionsMenu`) out of a bundle and cuts one control out |

`vrchat-toolkit-api` has no command yet; these are the whole subcommand surface.

### Features

`vrchat-toolkit-cli`'s `viewer` feature is on by default: it carries the `view` subcommand and `vrchat-toolkit-viewer` (the renderer and `eframe`), so a machine that needs neither a window nor a PNG builds with `--no-default-features`.

```sh
cargo build --release                              # with view
cargo build --release --no-default-features        # the CLI alone (no view)
cargo build --release -p vrchat-toolkit-viewer     # the renderer alone
```

## Dependencies

The `unity-asset` crates are git dependencies (`git = "https://github.com/NaeCqde/unity-asset"`, `branch = "main"`; the revision used is pinned in `Cargo.lock`):

- `unity-asset-io`, `unity-asset-model`, `unity-asset-package`, `unity-textures`, `unity-yaml`, `unity-yaml-bridge`
- `unity-asset-rig`, and `unity-asset-restore` (with `features = ["export"]`)

External crates:

- `anyhow` 1.0, `clap` 4.6 (derive), `serde` 1.0, `serde_json` 1.0, `md4` 0.10, `lz4_flex` 0.14 — the last two give `vrchat-toolkit-vrca` the `CAB-` name (MD4) and a bundle's LZ4 block table
- `reqwest-toolkit` (git) — the HTTP, the retries and the 429 waits
- `tokio` 1.54 — the waits in `vrchat-toolkit-api`, the file IO in the CLI
- `image` 0.25.10 (only its `png` feature) with `png` 0.18.1 (pinned with `=0.18.1`) and `eframe` 0.29.1 — `view`'s PNG and window; `png` is pinned so that the same input yields the same bytes

## Commands

`--json` and `--as <bundle|package|json>` are global: `vrchat --json avatar B` and `vrchat-toolkit avatar B --json` are the same command. `--as` names the format of a stdin or extensionless input when its content cannot be sniffed.

| Command | What it does |
|---|---|
| `vrchat-toolkit avatar <bundle>` | resolves each avatar's humanoid bones and `m_TOS` |
| `vrchat-toolkit stats <bundle>` | VRChat's avatar performance statistics and the Performance Rank they imply, for PC and mobile |
| `vrchat-toolkit avatar-id <bundle>` | the avatar ID embedded in the bundle, and the platform it was built for |
| `vrchat-toolkit set-avatar-id <bundle> <new-id> [--clear] [--out PATH] [--single-block]` | rewrites the avatar ID together with its `CAB-` name (`--clear` takes the ID out; default: `<new-id>.vrca` next to the input, an existing file is never overwritten) |
| `vrchat-toolkit view <bundle> [--out FILE.png] [--width px] [--height px]` | draws it in 3D; with `--out` it writes a PNG and stops, without it an interactive window opens |
| `vrchat-toolkit restore <bundle> [--out FILE] [--assets-dir [DIR]] [--shader-map JSON] [--script-map JSON]` | writes the `.unitypackage` (default `output.unitypackage`); with `--assets-dir` it also writes the project tree (bare flag: `output`), and the names it could not resolve go to stderr |
| `vrchat-toolkit map <INPUTS>... [--out DIR] [--shader-map JSON] [--script-map JSON]` | write the two tables, scanned from a project folder (`Assets` or above), a `.unitypackage` or a `.zip` (`-` reads a package from stdin) |
| `vrchat-toolkit package-read <file>` | lists the entries and the structural problems of a package |
| `vrchat-toolkit package-unpack <file> [--out DIR]` | extracts to `DIR/<guid>/{asset,asset.meta,pathname,preview.png}` (default `output`) |

An input is a bundle (`.vrca`, `.unity3d`, `.bundle`, `.bytes`, `.ab`), a `.unitypackage` or a JSON reference map. `-` reads stdin. Without `--out` a command writes `output.<ext>` for a file and `output/` for a directory; `--out -` streams to stdout (not with `--json`).

### What `avatar-id` reads

The avatar ID the bundle carries (`avtr_` plus a UUID, 41 bytes) and the platform it was built for. The ID sits in the `PipelineManager`'s `blueprintId` and in the prefab and asset names, and the scan at upload compares it with the avatar record. A bundle with no ID is `none`, not a failure (`null` under `--json`), and the nil UUID `set-avatar-id --clear` writes (`avtr_00000000-0000-0000-0000-000000000000`) reads as no ID too; only a bundle with several different IDs is a failure (exit code 3). The platform comes from the `BuildTarget` in the header of the serialized file (5 and 19 Windows, 13 Android, 9 iOS), and is `null` when it cannot be read.

`--json` returns `bundle`, `avatarId` and `platform` (`windows` / `android` / `ios` / `null`).

### What `set-avatar-id` rewrites

The avatar ID, and with it Unity's serialized-file name `CAB-`: the MD4 of `prefab-id-v1_<id>_<build>.prefab.unity3d`, which the scan checks. Both are the same length everywhere, so they are replaced where they stand in the bytes and the layout does not move. The rewritten stream is verified before it is packed again (no old ID or `CAB-` left, as many new IDs as were replaced), and only the blocks that changed are compressed anew.

- `--out PATH` names the file (`-` writes it to stdout; never together with `--json`). Without it the bundle goes next to the input as `<new-id>.vrca`, and when that exists `<new-id> (2).vrca`, `(3)`, … so an existing file is never overwritten (the same numbering the avatar uploader uses)
- `--single-block` merges the blocks into the single LZMA block Unity writes; without it only the changed blocks are re-encoded
- `--clear` takes the ID out. An empty string would change the length of the bundle name and with it of the `CAB-` name, so the nil UUID (`avtr_00000000-0000-0000-0000-000000000000`) is written where the ID stood instead: still 41 bytes, so the layout does not move, and `avatar-id` reads it as `none`. Writing an ID into such a bundle works, so clearing is reversible. A bundle that carries no ID at all cannot be given one: its name would have to grow, which moves every object after it (that needs the bundle written again, not rewritten)
- The new ID is checked before anything is done (`not an avatar ID: ...`). A bundle with no ID or several, and a bundle without a `CAB-` name, fail too

`--json` returns `bundle`, `out`, `oldId`, `newId`, `oldCab`, `newCab`, `buildNumber`, `idReplacements`, `cabReplacements`, `cleared` and `singleBlock`.

### What `stats` counts

`stats` reports VRChat's avatar performance statistics from the bundle alone and derives the Performance Rank from the official limits. No VRChat account, no network, no Unity. The limits are copied row for row from <https://creators.vrchat.com/avatars/avatar-performance-ranking-system/> (fetched 2026-12-11; the PC table and the mobile table).

- Scope: the avatar only. Of the bundle's `Avatar`s, the outermost one with the most GameObjects under it is taken and every component on its `Transform` subtree counts (the Animator's position is not consulted). With no `Avatar` at all the whole bundle is counted and the output says `scope: bundle`.
- Disabled GameObjects and components count too: nothing is filtered by `m_IsActive` or `enabled`, as the page requires.
- Triangles: `indexCount / 3` summed over `m_SubMeshes` of the meshes the avatar's renderers use; unreferenced meshes do not count.
- `Bounds Size`: the union of the renderers' local AABBs, carried through the transform hierarchy's world matrix, printed as `WxHxD` in metres.
- `Bones`: the union of `m_HumanDescription.m_Skeleton` and every skinned mesh's `m_Skin`, de-duplicated by path id.
- PhysBones: MonoBehaviours whose `m_Script` resolves to a `MonoScript` classed `VRCPhysBone` / `VRCPhysBoneCollider`. Affected transforms are the subtree of a bone's root minus the subtrees of its `ignoreTransforms`. A MonoBehaviour whose script name cannot be resolved is counted in `unknownScripts` and never guessed.
- Constraints: any resolved class ending in `Constraint` (Unity's own and VRChat's `VRCParentConstraint` and the like); `Constraint Depth` is the longest chain of constrained transforms (a cycle is cut, not followed).
- `Raycasts`: MonoBehaviours whose `m_Script` resolves to the class name `VRCRaycast`. The page does not say whether the stat counts rays or components, so this counts components; that reading is listed in `assumptions` in the JSON. Footnote 2 of the page caps `VRCRaycast` at 80 components per avatar on every platform, so the text output adds a warning line above that.
- `Total Cloth Vertices`: the sum of `m_VertexData.m_VertexCount` over the meshes of the `SkinnedMeshRenderer` on each GameObject that carries a `Cloth` (the `Cloth` component itself stores no vertex list).

Three stats are estimates and are listed in `estimated`:

- `Texture Memory`: the size the bundle records for each texture the avatar's materials use (`m_CompleteImageSize`, the imported data itself). A Crunch format is sized as the format it expands to (DXT1 / DXT5 / ETC_RGB4 / ETC_RGBA8), and a texture with mips (`m_MipCount > 1`) counts 4/3 of it. This approximates what Unity allocates and does not see the 2× between, say, BC7 and DXT1.
- `PhysBones Collision Check Count`: affected transforms × the colliders under that bone. VRChat does not document its own figure, so this is a formula, not a measurement. Multiplying by every collider in the avatar was tried too and rejected: it disagrees with VRChat's rank on 2 of 126 comparisons (avatars whose colliders sit outside the chains), dropping a Medium and a Poor to Very Poor.
- `Forwarded Parameters`: the distinct non-empty values of the `parameter` field (`m_Parameter` on some bundles) that the avatar's components carry, trimmed — PhysBones and Contacts both name the parameter they write. The page does not define the stat, so this is a formula, not a measurement.

One stat cannot be read from a bundle: `Face Tracking Operations` (it needs VRChat's own face-tracking data). It is `null` in the JSON and `not readable from a bundle` in the text.

The overall rank is the **worst** single stat: at or below the Excellent limit is Excellent, above Excellent but within Good is Good, and so on; above the Poor limit is Very Poor (unbounded). The counting was checked against VRChat's own rank for 15 avatars of one account, PC and mobile, 30 ranks in all, and agrees with every one. `--json` returns one document with `scope`, `bundle`, `stats`, `estimated`, `assumptions` (each stat whose definition had to be read one way, and that reading), `ranks` (`pc` / `mobile`), `worst` (the name of the stat that set each rank), `limits` (the URL above) and `unknownScripts`. The text output prints the two overall ranks, one aligned line per stat with the rank it alone gives and the next limit, then the combinations that multiply cost.

```sh
vrchat-toolkit stats avatar.vrca --json
```

### What `view` draws

It walks the bundle's scene graph, gathers the `MeshRenderer`s and `SkinnedMeshRenderer`s and rasterizes their vertices on the CPU (Z buffer, back-face culling; a material's colour comes from `_Color` and `_ColorDim`, else a default). Lighting is a key light, a fill light, a hemispherical ambient and a rim; no texture is sampled. There is no texture, no shadow and no skinning, so it is for checking shape and colour. In the window, drag to rotate, scroll to zoom, and switch between `ViewPreset`s (Front, Back, Left, Right and the rest).

```sh
vrchat-toolkit view avatar.vrca --out out.png --width 480 --height 480 --json
```

`--json` returns `bundle`, `unityVersion`, `meshes` (how many meshes the bundle has), `activeMeshes` (how many were drawn), `submeshes`, `triangles`, `vertices`, `bounds` (`min`/`max`), `width`, `height` and `png` (where it was written; only with `--out`).

The same input and the same binary give a byte-identical PNG. `--width` / `--height` apply only with `--out` and default to 960; a size outside 64 to 960 is clamped into it.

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

### vrchat-toolkit-viewer

It lives in `crates/vrchat-toolkit-viewer`: reading a bundle, building the `Scene`, and drawing it to a PNG or a window are all here. The window (`eframe`) is a dependency of this crate, but the drawing itself does not need one.

- `load_scene_from_path(&Path) -> Result<Scene>` / `load_scene_from_bytes(&[u8], label: &str) -> Result<Scene>` — build the scene graph; a `Scene` holds `RenderSubMesh`es (vertices, normals, triangles, material colours) plus `bounds`, `unity_version` and the totals (`meshes`, `submeshes`, `triangles`, `vertices`)
- `render_scene_to_png(&Scene, &Path, width: u32, height: u32)` / `render_scene_to_png_bytes(&Scene, width, height) -> Result<Vec<u8>>` — draw offscreen
- `render_file_to_png(path, &Path, width, height)` / `render_bytes_to_png(&[u8], label, &Path, width, height)` — from reading to drawing in one call
- `Camera`, `ViewPreset`, `RenderOptions` — the view point, the presets (front, side, back and so on), the background colour and supersampling
- `PreviewWindow`, `run_standalone(PathBuf)`, `run_scene(Scene, label: &str)` — the interactive window
- `f16_to_f32(bits: u16) -> f32` — for reading half-precision vertex attributes

The renderer reads the serialized files through `unity-asset-io`'s `Value`. Vertex attributes are picked up by following the channels in `m_VertexData` (stream, offset, format, dimension), and `f32`, `f16` and normalized integers all read. A bundle without type trees cannot be read for meshes and is wrapped in `this bundle carries no type trees: its meshes cannot be read` (an uploaded VRChat avatar does carry them).

### vrchat-toolkit-vrca

It lives in `crates/vrchat-toolkit-vrca`. It owns the avatar ID inside a bundle — reading it, and rewriting it together with the `CAB-` name — including the container side (how the blocks are compressed and laid out).

- `avatar_id(&[u8]) -> Result<String>` / `platform(&[u8]) -> Option<Platform>` — the bundle's ID and the platform it was built for (`Platform::Windows` / `Android` / `Ios`)
- `is_avatar_id(&str) -> bool`, `cab_name(id, build_number) -> String` — the shape of an ID, and `CAB-` plus the MD4 of the bundle name
- `rewrite(&[u8], &Options) -> Result<(Vec<u8>, Report)>` — rewrites the ID (`Options::new_id`; `None` only re-encodes) and the `CAB-` name, and rebuilds the blocks: `Options::single_block` merges them into one, `Options::lzma_preset` sets the compression of the changed blocks (2 by default)
- `Report` — the old and new ID, the `CAB-` names before and after, the build number and how many replacements were made
- `fixtures` — bundles built from scratch for tests (`avatar_bundle()`, `android_avatar_bundle()`, `OLD`, `NEW`)

### vrchat-toolkit-vrc

It lives in `crates/vrchat-toolkit-vrc` (moved here from `unity-asset`'s `unity-asset-vrc`). It reads a `VRCExpressionsMenu`'s controls straight out of the object body, without the type tree, and cuts exactly one of them out. Which control an avatar should lose is the caller's policy, not a property of the format, and it does not write a bundle: a caller applies the new body with `unity_asset_io::Edit::bytes(file, path_id, body)`.

- `Menu::parse(path_id: i64, body: &[u8]) -> Result<Menu>` — walks `m_Controls` and records the byte range each control occupies; a `Menu` holds `path_id`, `name` and `controls`
- `Control` — `name`, `kind`, `parameter`, `sub_menu`, `start`, `end`; `CONTROL_SUBMENU` (103) is the control type that links to another menu
- `without_control(body: &[u8], menu: &Menu, index: usize) -> Result<Vec<u8>>` — the body with control `index` cut out. Only the count and that control's bytes change: every field is inline, so no offset needs patching and every other byte stays where it was
- `root_menu(&Bundle) -> Result<Option<(usize, i64)>>` — the root menu as `(file index, path id)`: the one `VRCAvatarDescriptor.expressionsMenu` points at, else the only menu nothing links to. The descriptor's layout changes between SDK versions, so it is read by scanning for a pointer rather than field by field, and nothing is decided when the scan is not conclusive
- `fixtures` — bundles assembled for tests (the readers only ever see a bundle `unity-asset-io` parsed)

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

There are 117 tests (CLI 41, `vrchat-toolkit-api` 45, `vrchat-toolkit-restore` 3, `vrchat-toolkit-vrca` 12, `vrchat-toolkit-vrc` 12, `vrchat-toolkit-viewer` 4). A test that needs a sample bundle skips itself when `/tmp/sm4task/sample_a.bundle` and `/tmp/sm4task/sample_b.bundle` are missing.

Release builds use `lto = true` and `codegen-units = 1`.

## CI

- `ci.yml`: on every push and pull request, tests on Windows, macOS and Linux, then builds four platforms (Linux x86_64, Linux aarch64, Windows x86_64, macOS arm64)
- `release.yml`: a `v*` tag or a manual run releases that tag; a push to `main` updates `latest`. The artifacts are macOS arm64, Windows x86_64, Linux x86_64 and Linux aarch64; the macOS one is self-signed and each file gets a `.sha256`
- `security.yml`: the weekly security maintenance

`ci.yml` and `release.yml` both check this repository and `NaeCqde/unity-asset` out side by side before running cargo.
