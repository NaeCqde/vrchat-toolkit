# 変更履歴

## 未リリース

- `upload_file` のストレージへの `PUT` に `Request::once()` を付けた。署名付き URL は 1 回限りなので、500 も 429 も再送しない(以前は既定のリトライで 3 回送っていた)。テスト `a_storage_that_answers_500_is_not_tried_again` で、500 を 1 回だけ受け取ることを固定している

## v0.3.1 (2026-12-06)

- `vrchat-toolkit-api` に `upload_file` / `upload_path` を足した。create → ハッシュ → version → PUT(またはパート)→ finish → `GET /file/{id}` を 1 回で行う。コンテンツはストリームで渡し、全体は保持しない。MD5 が version より前になるのでソースは 2 回呼ばれ、2 度目は送りながら MD5 を測って 1 度目と比べる(違えば `UploadError::Stream` で `finish` しない)。失敗は `UploadError`(2xx 以外は `Error::Api` のまま)
- リリースのマトリクスに `Linux-aarch64`(`ubuntu-24.04-arm`)を足した。v0.3.0 までは 3 つだけ配布していて、aarch64 のバイナリが欠けていた

このファイルは毎回ゼロから書き直す前提です。要点は先頭 20 行以内に置きます。

## v0.3.0 (2026-12-06)

- `vrchat-toolkit-api` で `stream` を既定で有効にした(`reqwest-toolkit/stream`)。`Request::send_stream()` で本文を少しずつ受け取れる(ダウンロードの進捗、ファイルへの直接書き込み)。不要なら `default-features = false`
- `reqwest-toolkit` を最新に更新した(`send_stream` と、逐次読みにも効く待ち時間の規則)

- `vrchat_scope()` を `vrchat_rules()` にした。待ちは URL パターンごとの設定(`Rules`)になり、詳しく書いたパターンが優先される
- 429 の `Retry-After` に足していた 5 秒をやめた(既定 0 秒。必要なら `retry_after_margin` で足す)
- `reqwest-toolkit` を最新に更新した(応答の圧縮 gzip / brotli / deflate / zstd と、`rustls-tls-native-roots`(OS の証明書)が既定で入る)。`vrchat-toolkit-api` はその既定をそのまま受け取る

- `vrchat-toolkit-api` の `builder()` が待ち時間の既定を VRChat 向けに上書きするようにした: 間隔 1 秒、429 は `Retry-After`+5 秒(上限 1 日)または 1 時間を 5 回まで、5xx は 0.5 秒から 30 秒までのバックオフ(ゆらぎ有り、3 回まで)。待ちの対象は `https://*.vrchat.cloud/*` だけで、S3 への上げ下げは待たず、API の間隔も押し広げない(`vrchat_retry()` / `vrchat_scope()` で取り出せる)
- バンドルから `.unitypackage` を書き出すコマンドを `restore` にした(以前の `package`)。既定で `output.unitypackage` を書き、`--assets-dir [DIR]` を付けたときだけプロジェクトツリー(DIR を省くと `output`)も書く。解決できなかったシェーダ名とスクリプト名は stderr に参照数つきで並べる(`--json` でも `unresolved` に入る)。`.unitypackage` を読む 2 つは `package-read` / `package-unpack` のまま
- `--out` を省いたときの既定を `output.*` に揃えた(`map` は `output/`、`package-unpack` も `output/`)。以前はカレントディレクトリか標準出力だった

- クレート名をリポジトリ名に合わせた(`vrchat-api` → `vrchat-toolkit-api`、`vrchat-cli` → `vrchat-toolkit-cli`、`vrchat-restore` → `vrchat-toolkit-restore`)。`unity-asset` 側のクレートも `unity-asset-*` で読む
- `map` コマンドを足した。プロジェクトの `Assets` 以上のフォルダ、`.unitypackage`、`.zip` から `shader-map.json` と `script-map.json` を作る。走査は `unity-asset-restore` の `map` モジュールで、出発点は同梱の表(VRChat の行を含む)
- 実行ファイル名をリポジトリ名に合わせ、`vrchat` から `vrchat-toolkit` にした。CI とリリースのアセット名も `vrchat-toolkit-<platform>` になった

## v0.1.2

- HTTP クライアントを `reqwest-toolkit`(`NaeCqde/reqwest-toolkit`、git 依存)に切り出した。`vrchat-toolkit-api` はその再エクスポートに、VRChat のベース URL と `User-Agent` を足した薄い層になった
- 401 の扱いを `Unauthorized::{Hook, Caller}` で初期化時に選べる。`on_unauthorized_for([...], hook)` でフックを呼ぶホストを限定する
- 同時に 401 になったリクエストはログインを 1 回だけ実行して待つ
- CLI と CI のパスを `vrchat-toolkit` に合わせた(ワークフローが存在しない `vrchat-toolkit/target` を見ていた)
- 依存する git の URL を `unity-asset`(旧 `unity-rs`)に直した。文書の旧名も消した

## v0.1.1

- `unity-asset-rig` と、バンドルの書き出し(`unity-export` を改名)を `unity-asset` に移した。名前は `unity-asset-restore` で、API は feature `export` の後ろ(既定は無効)。このリポジトリの CLI と `unity-cli` は有効にして読む
- `unity-asset` へは git で依存する(`branch = "main"`、リビジョンは `Cargo.lock` に固定)。CI の横並び checkout は不要になった
- `vrchat recover` を `vrchat restore` に改名(`--json` の `recover` キーも `restore`)

## v0.1.0

- ワークスペースは 4 クレート: `vrchat-toolkit-cli` (`vrchat-toolkit` バイナリ)、`unity-asset-rig`、`unity-export`、`vrchat-toolkit-api`
- `vrchat-toolkit avatar` が humanoid のボーンと `m_TOS` をシーングラフのノードに解決する
- `vrchat-toolkit package` がバンドルを `.unitypackage` に書き出す。prefab、マテリアル、アニメーション、メッシュ、テクスチャ、音声、Cubemap、フォルダを含む
- `vrchat-toolkit package-read` がエントリ一覧と構造上の問題を出し、`vrchat-toolkit package-unpack` が `<out>/<guid>/` に展開する
- 出力契約: 標準出力はデータだけ、人間向けのテキストは標準エラー出力。`--json` はグローバル。終了コードは 0/2/3/4/5
- GUID とパス名は決定的。パス名は `Assets/<バンドル名>/<クラス>/<名前 or path id>.<拡張子>`
- バンドルのランタイムレイアウトを Unity 2022.3 の並びに直して書き出す (7 クラス)
- シェーダ 279 件、スクリプト 22 件の対応表を同梱し、既定で使う。`--shader-map` / `--script-map` で重ねられる
- `vrchat-toolkit-api` は REST API の土台 (429 の待ち直し、指数バックオフ、401 のフック、リクエスト間隔、差し替え可能な時計)
- テスト 61 個。サンプルのバンドルが無い環境では、それを使うテストを飛ばす
- CI は 3 OS でテストして 4 プラットフォームをビルドし、リリースは 3 プラットフォーム (macOS のみ自己署名)
