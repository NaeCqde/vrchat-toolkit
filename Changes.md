# 変更履歴

## 未リリース

- `unity-asset` から `unity-asset-vrc` を `vrchat-toolkit-vrc` として移した。`VRCExpressionsMenu` のコントロールを型ツリー無しで読み、1 つ切り出すクレートで、中身はそのまま(`menu.rs` の `Control` / `Menu` / `CONTROL_SUBMENU` / `without_control`、`descriptor.rs` の `root_menu`)。`unity-asset-io` への依存はほかのクレートと同じ git 依存 (`branch = "main"`、`default-features = false`) に揃えた。テストは 12 個

- `vrchat-toolkit-vrca` が Unity 6 (6000.0) のバンドルを書き出せるようにした。Unity 6 はブロックテーブルをファイル末尾に置く (ヘッダの `0x80`)。`container::assemble` はヘッダのフラグをそのまま写していたのにテーブルを常にヘッダの直後に書いていたので、`set-avatar-id` が出す `.vrca` は読み直せなかった (`implausible block count`)。元のファイルと同じ位置に戻す。テスト用に Unity 6 の形の `fixtures::unity6_avatar_bundle` (ブロックテーブルが末尾で非圧縮) を足し、書き換えたバンドルが読み直せて ID / プラットフォームが変わることを固定した
- `set-avatar-id --clear` を足した。ID を消すのに空文字を書くとバンドル名と `CAB-` の名前の長さが変わり、レイアウトが動く。代わりに nil UUID (`avtr_00000000-0000-0000-0000-000000000000`) を ID のあった場所に書くので、41 バイトのまま・同長置換で済み、もう一度 ID を書けば元に戻る。`avatar-id` は nil UUID も ID 無しとして `none` (`--json` は `null`) と読み、`ID が無い` はエラーではなくなった (複数の ID はエラー)。ID がまったく無いバンドルに ID を与えるのは、名前が長くなって後ろのオブジェクトがずれるため未対応 (拒否して理由を出す)
- `vrchat-toolkit-vrca` クレートを足した。バンドル内のアバター ID (`avtr_` + UUID の 41 バイト) を読み、`CAB-` の名前 (`prefab-id-v1_<id>_<build>.prefab.unity3d` の MD4) ごと書き換える。ID は `PipelineManager` の `blueprintId` とプレハブ / アセットの名前に入っていて、アップロード時のスキャンがアバターレコードと突き合わせる。どちらもどこでも同じ長さなのでバイト列のまま置き換え、レイアウトは動かさない。書き換えた中身は圧縮する前に検証し、変えたブロックだけを圧縮し直す (既定の LZMA preset 2、`single_block` は Unity が書く 1 ブロックにまとめる)。テスト用にバンドルを組み立てる `fixtures` を持つ
- `avatar-id` と `set-avatar-id` サブコマンドを足した。`avatar-id` はバンドルの ID と、シリアライズされたファイルのヘッダの `BuildTarget` から決まるプラットフォーム (`windows` / `android` / `ios`、読めなければ `null`) を出す。`set-avatar-id` は ID と `CAB-` を書き換え、`--out` (`-` は標準出力、`--json` とは併用不可) が無ければ入力の隣に `<new-id>.vrca`、既にあれば `<new-id> (2).vrca`、`(3)` … と進んで既存のファイルを上書きしない。`--json` は `avatar-id` が `bundle` / `avatarId` / `platform`、`set-avatar-id` が `bundle` / `out` / `oldId` / `newId` / `oldCab` / `newCab` / `buildNumber` / `idReplacements` / `cabReplacements` / `cleared` / `singleBlock` を返す
- `README.md` と `README.en.md` に 2 つのコマンドとクレートの節を足した
- `stats` サブコマンドを足した。バンドルだけで VRChat のアバターのパフォーマンス統計を出し、公式の制限表(<https://creators.vrchat.com/avatars/avatar-performance-ranking-system/>、2026-12-11 取得)から PC と mobile の Performance Rank を決める。対象はバンドル内の `Avatar` のうち**いちばん外側で配下の GameObject が最も多いもの**の `Transform` 部分木に付いたコンポーネントだけで(Animator の位置は見ない、`Avatar` が無ければバンドル全体で `scope` が `bundle` になる)、`m_IsActive` / `enabled` では絞らない。ランクは最も悪い 1 項目で決まる。三角形と `Bounds Size`(ワールド行列で包んだ `WxHxD`)と `Bones`(骨格と `m_Skin` の和集合)と `Raycasts`(`VRCRaycast` のコンポーネント数、ページの脚注 2 の 80 個が上限なので超えたらテキストに警告を出す)は実測、`Texture Memory`(バンドルの `m_CompleteImageSize` を合計し、Crunch は展開後の形式で数え、mip があれば 4/3 倍)と `PhysBones Collision Check Count`(効いている Transform × そのボーンの配下にあるコライダー。アバター全体のコライダーで掛ける読み方も試したが、公式の順位と 126 通中 2 件ずれるので採らなかった)と `Forwarded Parameters`(コンポーネントの `parameter` / `m_Parameter` の名前を trim して空を捨て、重複を消した数)は推定(`estimated` に入る)、`Face Tracking Operations` はバンドルから読めないので `null`。`Raycasts` をコンポーネント数とするのはページに定義が書かれていないためで、こういう読み方を `assumptions`(`Raycasts`、`Forwarded Parameters`)に 1 行ずつ出る。PhysBones / Contacts / 制約は `m_Script` の `MonoScript` のクラス名で判定し、解決できない MonoBehaviour は `unknownScripts` に数えるだけで推測しない。`--json` は `scope`、`bundle`、`stats`、`estimated`、`assumptions`、`ranks`、`worst`、`limits`、`unknownScripts` を返す。1 アカウントのアバター 15 体・PC と mobile の計 30 通りで、VRChat 自身の順位とすべて一致することを確かめた(テクスチャの数え方と対象の決め方はこの突き合わせで直した)
- `README.md` と `README.en.md` に `stats` の節を足した(何を数えるか、どれが推定か、何が読めないか、制限値の URL、`Raycasts` の 80 個の上限)
- 3D プレビューを `vrchat-toolkit-viewer` に切り出し、`view` サブコマンドを足した。Unity も SDK も使わずに、バンドルのシーングラフを CPU でラスタライズして PNG を書く(`--width` / `--height`、既定 960)か、`eframe` の対話ウィンドウで回す。`--json` は `meshes`、`activeMeshes`、`submeshes`、`triangles`、`vertices`、`bounds`、`unityVersion`、`png` を返す。`png` を `=0.18.1` に固定したのは、同じ入力から同じバイトの PNG を出すため。`vrchat-toolkit-cli` の feature `viewer` は既定で有効で、`--no-default-features` で `view` ごと外れる
- `README.md` を新しい構成に合わせて書き直した(`view` と `vrchat-toolkit-viewer`、feature、依存、テスト 68 個)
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
