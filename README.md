# vrchat-toolkit

[English](README.en.md) | 日本語

VRChat のアバターのバンドルを読み、`.unitypackage` を組み立てる Rust のワークスペースです。コマンド `vrchat-toolkit` で、バンドル内のリグを調べ、バンドルを Unity プロジェクトに取り込める `.unitypackage` に書き出せます。

## クレート

| クレート | 種別 | 内容 |
|---|---|---|
| `crates/vrchat-toolkit-cli` | バイナリ `vrchat-toolkit` | `avatar`、`package`、`map`、`package-read`、`package-unpack` |
| `crates/vrchat-toolkit-api` | ライブラリ | `reqwest-toolkit` に VRChat の既定値 (ベース URL と `User-Agent`) を載せた薄い層。アバターのアップロードで使うエンドポイントは型付き (`VrchatApi`) |

`vrchat-toolkit-api` はまだコマンドを持ちません。`vrchat-toolkit` のサブコマンドは上の 5 つだけです。

Unity 一般のクレートは `unity-asset` にあります。このリポジトリが使うのは次の 2 つです。

| クレート | 内容 |
|---|---|
| `unity-asset` の `crates/unity-asset-rig` | humanoid のボーン名と `m_TOS` をシーングラフのノードに解決する |
| `unity-asset` の `crates/unity-asset-restore` | バンドルを `.unitypackage` に書き出す。API は feature `export` の後ろにあり、既定では無効。`map` が使う `map` モジュール(と `.zip` を読む `zip` feature)も持つ |

既定で無効な feature はクレート側に置きます。`vrchat-toolkit` は `unity-asset-restore` を
`features = ["export", "zip"]` 付きで読むので、`cargo build` でも `package`、`map` が入ります。

## 依存

`unity-asset` のクレートには git で依存します(`git = "https://github.com/NaeCqde/unity-asset"`、`branch = "main"`、使うリビジョンは `Cargo.lock` に固定)。

- `unity-asset-io`、`unity-asset-model`、`unity-asset-package`、`unity-textures`、`unity-yaml`、`unity-yaml-bridge`
- `unity-asset-rig`、`unity-asset-restore`(`features = ["export"]`)

外部クレートは次のとおりです。

- `anyhow` 1.0、`clap` 4.6 (derive)、`serde` 1.0、`serde_json` 1.0
- `reqwest-toolkit` (git) — HTTP、再試行、429 の待機
- `tokio` 1.54 — `vrchat-toolkit-api` の待機、CLI のファイル入出力

## コマンド

`--json` と `--as <bundle|package|json>` はグローバルです。`vrchat --json avatar B` と `vrchat-toolkit avatar B --json` は同じ意味になります。`--as` は、標準入力や拡張子の無い入力の形式を内容から判別できないときに使います。

| コマンド | 内容 |
|---|---|
| `vrchat-toolkit avatar <bundle>` | アバターごとに humanoid のボーンと `m_TOS` を解決する |
| `vrchat-toolkit restore <bundle> [--out FILE] [--assets-dir [DIR]] [--shader-map JSON] [--script-map JSON]` | `.unitypackage` を書き出す（既定 `output.unitypackage`）。`--assets-dir` を付けたときだけプロジェクトツリーも書き出す（DIR を省くと `output`）。解決できなかった名前は stderr に列挙する |
| `vrchat-toolkit map <INPUTS>... [--out DIR] [--shader-map JSON] [--script-map JSON]` | 対応表を作る。入力はプロジェクトの `Assets` 以上のフォルダ、`.unitypackage`、`.zip`(`-` は標準入力のパッケージ) |
| `vrchat-toolkit package-read <file>` | エントリの一覧と、パッケージの構造上の問題を出す |
| `vrchat-toolkit package-unpack <file> [--out DIR]` | `DIR/<guid>/{asset,asset.meta,pathname,preview.png}` に展開する（既定 `output`） |

入力はバンドル (`.vrca`、`.unity3d`、`.bundle`、`.bytes`、`.ab`)、`.unitypackage`、JSON の対応表のいずれかです。`-` を渡すと標準入力を読みます。`--out` を省いたときの出力先は、ファイルなら `output.<拡張子>`、ディレクトリなら `output/` です。`--out -` は標準出力に流します(`--json` と同時には使えません)。

### `map` が読むもの

`shader-map.json` と `script-map.json` を `--out`(既定は `output`)に書きます。出発点は同梱の
対応表(VRChat の行と `unity-asset` の行)で、`--shader-map` / `--script-map` を渡すとそれを
代わりに使います。スキャンした行は後ろに足されます。

- シェーダ: `Shader "Name"` の宣言から名前を、隣の `.shader.meta` から GUID を取る(`fileID` は 4800000)
- スクリプト: `namespace N` と `class C` から `N.C` を作る(`fileID` は 11500000)
- 同じ名前が別の GUID で現れたら最初を残し、残りを件数として報告する。間違った GUID は未解決より悪いため
- `.meta` の無いファイル、名前を取れないファイル、GUID が 32 桁の 16 進でない `.meta` は件数だけ報告して飛ばす

### `restore` が書き出すもの

- ルートの Transform ごとに 1 つの `.prefab`
- `.mat`、`.anim`、`.controller`、`.mask`
- Mesh、Avatar、ScriptableObject は `.asset`
- Texture2D は `.png` (8 ビット RGBA) と `TextureImporter`
- AudioClip は元のコンテナのまま `.ogg`、`.wav`、`.mp3`、`.aac` と `AudioImporter`。`.fsb` も書き出しますが、Unity は取り込めません
- RenderTexture は `.renderTexture` と `NativeFormatImporter`
- Cubemap は面ごとの 6 枚の PNG と `<name>.json`。Unity は画像から Cubemap を取り込めないため、ピクセルと面の順序だけを残します
- `Assets/<バンドル名>` と `Assets/<バンドル名>/<クラス>` のフォルダ

パス名は `Assets/<バンドル名>/<クラス>/<名前 or path id>.<拡張子>` です。GUID は `sha256(バンドル名, クラス, path id)` を v4 の形に整えたものです。どちらも同じ入力からは同じ値になり、実行のたびに変わりません。

### Unity が読める形にする

バンドルの型ツリーはランタイム用のレイアウトです。エディタ用のヘッダや `serializedVersion` が無く、ランタイム専用のフィールドを持ちます。そのままでは Unity が空のアセットとして読むことがあるため、`shape` モジュールが Unity 2022.3 の書く並びに直します。対象は Mesh、GameObject、Transform、SkinnedMeshRenderer、MeshRenderer、MeshFilter、Animator の 7 クラスです。並びは Unity 自身が保存した `refmesh.asset` と `refprefab.prefab` から採っています。

### Unity プロジェクトを書き出す (`restore`)

`vrchat-toolkit restore B.vrca` は、既定でカレントディレクトリの `output.unitypackage` に書きます。

- `--assets-dir [DIR]` を付けたときだけプロジェクトツリー (`DIR/Assets/...`) も書きます。DIR を省くと `output` です。
- 同梱のシェーダ / スクリプト表をそのまま使うので、表を手で渡す必要はありません (`--shader-map` / `--script-map` で重ねられます)。
- 標準エラー出力に、**表で解決できなかったシェーダ名とスクリプト名**を参照数つきで並べます。そこに出た名前が、Unity 側で「missing」になる部分です。
- `--out -` はパッケージを標準出力に流します (`--json` と同時には使えません)。

### 参照とレポート

`PPtr` は、参照先のアセットの `{fileID, guid, type}` に書き換えます。書き換えられなかった参照は黙って捨てずにレポートへ残します。

既定で使うシェーダ名とスクリプトの対応表は、`unity-asset-restore` の表に VRChat の行を重ねたものです (シェーダ 316 件、スクリプト 72 件)。`--shader-map` と `--script-map` で渡した表は、その上に重ねます。

`--json` の `package` はレポートを 1 つの JSON で返します。キーは `bundleName`、`pathnameScheme`、`totals`、`classes`、`assets`、`references`、`rejected`、`unresolved` です。`unresolved` は未対応のシェーダ (`missingShader`)、解決できなかったスクリプト (`unresolvedScript`)、捨てた参照の種類 (`droppedReference`) を持ちます。

## 出力契約

**標準出力にはデータだけを書きます。** `--json` なら JSON ドキュメント 1 つ、`package --out -` なら生成したファイルのバイト列です。それ以外は書きません。人間が読むものはすべて標準エラー出力に出します。結果の要約、書き出したファイルの報告、進捗、警告、ログ、`--help`、`--version`、エラーメッセージがそれです。

報告だけのコマンドは、`--json` なしでは標準出力が空になります。`--help` と `--version` は標準エラー出力に出て、終了コードは 0 です。

### 失敗

`--json` を付けて失敗すると、標準出力に 1 行 `{"error":"please read stderr"}` を書き、標準エラー出力に次の形のオブジェクトを書きます。

```json
{"error":{"message":"reading /nope/b.vrca: No such file or directory","kind":"input","command":"avatar","hint":"check the input path"}}
```

`message` は `--json` なしのときに `error: ` の後に出るのと同じ文です。`hint` は提案があるときだけ入ります。`--json` なしでは `error: <message>` が標準エラー出力に出ます。

### 診断

`VRCHAT_LOG` でログレベルを決めます。値は `off`、`error`、`warn` (既定)、`info`、`debug` で、`trace` は `debug` と同じ扱いです。ログは `[level] ...` の形で標準エラー出力に出ます。

### 終了コード

| コード | 意味 |
|---|---|
| 0 | 成功 |
| 1 | 報告することが無い (予約。この値を返すコマンドは今はありません) |
| 2 | 使用方法の誤り (`kind: "usage"`) |
| 3 | 入力の誤り: 読めない、解析できない (`kind: "input"`) |
| 4 | 出力の誤り: ファイルやストリームに書けない (`kind: "write"` / `"io"`) |
| 5 | 内部の誤り: ツールのバグ (`kind: "internal"`) |

## ライブラリ

### unity-asset-rig (`unity-asset`)

`unity-asset` の `crates/unity-asset-rig` にあります。`resolve_humanoid(&Avatar, &Scene, root: Option<usize>)` は `HumanoidBinding { human_name, bone_name, node }` を返します。同じ名前のノードが複数あるときは、`m_HumanDescription.m_Skeleton` の親名が一致するノードを選びます。`resolve_skeleton(&Avatar, &Scene, root: Option<usize>)` は `SkeletonBinding { hash, path, node }` を返し、`m_TOS` のパスをアニメーションパスで引きます。

### unity-asset-restore (`unity-asset`, 旧 `unity-export`)

`unity-asset` の `crates/unity-asset-restore` にあります。API は feature `export` の後ろにあり(`json`、`trivial`、`tables` も同様)、既定では無効です。`export(&Bundle, bundle_name: &str, &Options) -> Result<Exported>` が 1 回の書き出しの入口です。`Options` はシェーダとスクリプトの対応表 (`RefMap`) を持ちます。`Exported` は `package` (`Package::write` にそのまま渡せる) と `report` を持ちます。

### vrchat-toolkit-api

`reqwest-toolkit`(別リポジトリ)の再エクスポートに、VRChat の既定値だけを足した層です。`vrchat_toolkit_api::builder()` が `base_url` を `https://api.vrchat.cloud/api/1`、`User-Agent` を `vrchat-toolkit/<バージョン>` にした `ClientBuilder` を返します。`vrchat_toolkit_api::Client::builder()` はベース URL の無い汎用のビルダーです。

クライアント本体は `reqwest-toolkit` にあります。`Client` は 1 セッション (Cookie とヘッダ)、1 つの再試行ポリシー、1 つのリクエスト間隔を持ちます。`client.get/post/put/patch/delete(path)` で組み立て、`.query()`、`.header()`、`.json()`、`.form()`、`.body()`、`.timeout()` を付けて `.send().await` で送ります。応答は `status`、`headers`、`body` を持ち、`.text()` と `.json::<T>()` が使えます。

- 429 は `Retry-After` (既定で 5 秒の余裕を足す) か `rate_limit_wait` だけ待ち、`rate_limit_tries` 回まで待ち直します
- 5xx と通信エラーは指数バックオフ (500 ms から 2 倍ずつ、上限 30 秒、ゆらぎあり) で `max_attempts` 回まで試します
- 401 は `on_unauthorized` のフックを 1 リクエストにつき 1 回呼び、そのあと元のリクエストを送り直します。`Unauthorized::Caller` を選ぶとフックを呼ばず、呼び出し元に返します。同時に 401 になったリクエストはログインを 1 回だけ共有します
- `on_unauthorized_for([...], hook)` でフックを呼ぶホストを限定できます
- 待ちはすべて `Clock` を通すので、テストは実時間を待たずに待ち時間を測れます

既定値は、`base_url` が `https://api.vrchat.cloud/api/1`、`User-Agent` が `vrchat-toolkit/<バージョン>`、接続のタイムアウトが 30 秒、読みのタイムアウトが 60 秒、リクエスト間隔は無効 (0) です。Cookie とヘッダはベース URL と同じ origin にだけ送り、リダイレクトは追いません。

アバターのアップロードで使うエンドポイントには、拡張トレイト `VrchatApi`(`use vrchat_toolkit_api::VrchatApi;`)の 1 メソッドと、`types` の serde の型があります。`current_user()`、`verify_totp(code)` / `verify_email_otp(code)`、`avatars(&AvatarQuery)`、`avatar(id)`、`create_avatar` / `update_avatar` / `delete_avatar`、`create_file` / `file` / `create_file_version`、`start_*_version` / `finish_*_version`、`file_download_url`、`delete_file` です。どれも 2xx 以外は status とボディを持った `Error::Api` / `Error::Unauthorized` になります。

その部品をまとめてファイルを 1 回で上げるのが `upload_file` と `upload_path` です。コンテンツはストリーム (`futures_core::Stream<Item = Result<Bytes, E>>`) で渡し、全体は保持しません (同時に持つのは、送っている 1 パート分まで)。MD5 がバージョンを作る前に要るので、ソース (`Source<'_, S> = &mut dyn FnMut() -> S`) は 2 回呼ばれ、2 度目は読みながら MD5 を測って 1 度目のハッシュと比べます (違えば `UploadError::Stream`、`finish` はしない)。`part_size` が 0 なら全体を 1 回の PUT、そうでなければ `part_size` ずつに切って `?partNumber=` を付け、集めた ETag を `finish` に送ります (パートが無ければボディ無し)。署名はバージョンが `waiting` のときだけ上げます。`upload_path` はファイルを `tokio::fs` で 64 KiB ずつ読みます。失敗は `UploadError` (ストリームのエラー、ETag の欠け、`waiting` でないバージョン、2xx 以外の `Error`) で返ります。

制限は次のとおりです。実 API はまだ叩いていません (テストは `127.0.0.1` の偽サーバ相手です)。署名そのもの (VRChat の署名) は呼び出し側が作って渡します。ページングは持っていません。型はアップロードで読み書きするフィールドだけで、それ以外は `Response::json::<T>()` で呼び出し側が決めます。

## ビルドとテスト

`unity-asset` を隣にチェックアウトしてから実行します。

```sh
cargo build --release
cargo test  --release
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

テストは 63 個あります。サンプルのバンドルを使うテストは、`/tmp/sm4task/sample_a.bundle` と `/tmp/sm4task/sample_b.bundle` が無い環境では自分を飛ばします。

リリースビルドは `lto = true`、`codegen-units = 1` です。

## CI

- `ci.yml`: push と pull request のたびに Windows、macOS、Linux でテストし、4 プラットフォーム (Linux x86_64、Linux aarch64、Windows x86_64、macOS arm64) をビルドします
- `release.yml`: タグ `v*` か手動実行でそのタグのリリースを作り、`main` への push では `latest` を更新します。成果物は macOS arm64、Windows x86_64、Linux x86_64 の 3 つで、macOS のものは自己署名し、それぞれに `.sha256` を添えます
- `security.yml`: 週次のセキュリティ保守

`ci.yml` と `release.yml` はどちらも、このリポジトリと `NaeCqde/unity-asset` を隣どうしにチェックアウトしてから cargo を実行します。
