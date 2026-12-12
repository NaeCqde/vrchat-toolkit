# vrchat-toolkit

[English](README.en.md) | 日本語

VRChat のアバターのバンドルを読み、`.unitypackage` を組み立て、3D で描く Rust のワークスペースです。コマンド `vrchat-toolkit` で、バンドル内のリグを調べ、バンドルを Unity プロジェクトに取り込める `.unitypackage` に書き出せます。Unity も VRChat SDK も要りません。

## クレート

| クレート | 種別 | 内容 |
|---|---|---|
| `crates/vrchat-toolkit-cli` | バイナリ `vrchat-toolkit` | `avatar`、`stats`、`avatar-id`、`set-avatar-id`、`view`、`restore`、`map`、`package-read`、`package-unpack` |
| `crates/vrchat-toolkit-restore` | ライブラリ | `unity-asset-restore` に VRChat の行 (SDK のスクリプトとシェーダ) を重ねる |
| `crates/vrchat-toolkit-viewer` | ライブラリ | バンドルを描くソフトウェアレンダラ。Z バッファのラスタライザ、PNG のスナップショット、`egui` の対話ウィンドウ |
| `crates/vrchat-toolkit-api` | ライブラリ | `reqwest-toolkit` に VRChat の既定値 (ベース URL と `User-Agent`) を載せた薄い層。アバターのアップロードで使うエンドポイントは型付き (`VrchatApi`) |
| `crates/vrchat-toolkit-vrca` | ライブラリ | バンドル内のアバター ID を読み、`CAB-` の名前ごと書き換える。ブロックの圧縮と束ね方も持つ |
| `crates/vrchat-toolkit-vrc` | ライブラリ | VRChat のエクスプレッションメニュー(`VRCExpressionsMenu`)をバンドルの中から読み、コントロールを 1 つ切り出す |

`vrchat-toolkit-api` はまだコマンドを持ちません。`vrchat-toolkit` のサブコマンドは上の 9 つだけです。

### feature

`vrchat-toolkit-cli` の `viewer` は既定で有効です。`view` サブコマンドと、`vrchat-toolkit-viewer` (レンダラと `eframe`) をまとめて外すので、窓も PNG も要らない環境では `--no-default-features` でビルドします。

```sh
cargo build --release                              # view を含む
cargo build --release --no-default-features        # CLI だけ (view は無い)
cargo build --release -p vrchat-toolkit-viewer     # レンダラだけ
```

Unity 一般のクレートは `unity-asset` にあります。このリポジトリが使うのは次のとおりです。

| クレート | 内容 |
|---|---|
| `unity-asset-io` | バンドルの読み書き、シリアライズされたファイル、`Value`(型ツリーの無いバンドルも読む) |
| `unity-asset-model` | Unity のクラス (Mesh、GameObject、Transform、Renderer など) |
| `unity-asset-package` | `.unitypackage` を書く |
| `unity-asset-rig` | humanoid のボーン名と `m_TOS` をシーングラフのノードに解決する |
| `unity-asset-restore` | バンドルを `.unitypackage` に書き出す。API は feature `export` の後ろにあり、既定では無効。`map` が使う `map` モジュール(と `.zip` を読む `zip` feature)も持つ |

既定で無効な feature はクレート側に置きます。`vrchat-toolkit` は `unity-asset-restore` を
`features = ["export", "zip"]` 付きで読むので、`cargo build` でも `restore`、`map` が入ります。

## 依存

`unity-asset` のクレートには git で依存します(`git = "https://github.com/NaeCqde/unity-asset"`、`branch = "main"`、使うリビジョンは `Cargo.lock` に固定)。

- `unity-asset-io`、`unity-asset-model`、`unity-asset-package`、`unity-textures`、`unity-yaml`、`unity-yaml-bridge`
- `unity-asset-rig`、`unity-asset-restore`(`features = ["export"]`)

外部クレートは次のとおりです。

- `anyhow` 1.0、`clap` 4.6 (derive)、`serde` 1.0、`serde_json` 1.0、`log` 0.4
- `reqwest-toolkit` (git) — HTTP、再試行、429 の待機
- `tokio` 1.54 — `vrchat-toolkit-api` の待機、CLI のファイル入出力
- `md4` 0.10、`lz4_flex` 0.14 — `vrchat-toolkit-vrca` の `CAB-` の名前 (MD4) と、バンドルの LZ4 のブロック表
- `image` 0.25.10 (`png` だけ) と `png` 0.18.1 (`=0.18.1` で固定)、`eframe` 0.29.1 — `view` の PNG と窓。`png` を固定しているのは、同じ入力から同じバイトの PNG を出すためです

## コマンド

`--json` と `--as <bundle|package|json>` はグローバルです。`vrchat --json avatar B` と `vrchat-toolkit avatar B --json` は同じ意味になります。`--as` は、標準入力や拡張子の無い入力の形式を内容から判別できないときに使います。

| コマンド | 内容 |
|---|---|
| `vrchat-toolkit avatar <bundle>` | アバターごとに humanoid のボーンと `m_TOS` を解決する |
| `vrchat-toolkit stats <bundle>` | アバターのパフォーマンス統計と、そこから決まる Performance Rank(PC と mobile)を出す |
| `vrchat-toolkit avatar-id <bundle>` | バンドルに入っているアバター ID と、ビルドされたプラットフォームを出す |
| `vrchat-toolkit set-avatar-id <bundle> <new-id> [--clear] [--out PATH] [--single-block]` | アバター ID を `CAB-` の名前ごと書き換える(`--clear` は ID を消す。既定は入力の隣に `<new-id>.vrca`、既存のファイルは上書きしない) |
| `vrchat-toolkit view <bundle> [--out FILE.png] [--width px] [--height px]` | 3D で描く。`--out` を付けると PNG を書いて終わり、付けないと対話ウィンドウを開く |
| `vrchat-toolkit restore <bundle> [--out FILE] [--assets-dir [DIR]] [--shader-map JSON] [--script-map JSON]` | `.unitypackage` を書き出す（既定 `output.unitypackage`）。`--assets-dir` を付けたときだけプロジェクトツリーも書き出す（DIR を省くと `output`）。解決できなかった名前は stderr に列挙する |
| `vrchat-toolkit map <INPUTS>... [--out DIR] [--shader-map JSON] [--script-map JSON]` | 対応表を作る。入力はプロジェクトの `Assets` 以上のフォルダ、`.unitypackage`、`.zip`(`-` は標準入力のパッケージ) |
| `vrchat-toolkit package-read <file>` | エントリの一覧と、パッケージの構造上の問題を出す |
| `vrchat-toolkit package-unpack <file> [--out DIR]` | `DIR/<guid>/{asset,asset.meta,pathname,preview.png}` に展開する（既定 `output`） |

入力はバンドル (`.vrca`、`.unity3d`、`.bundle`、`.bytes`、`.ab`)、`.unitypackage`、JSON の対応表のいずれかです。`-` を渡すと標準入力を読みます。`--out` を省いたときの出力先は、ファイルなら `output.<拡張子>`、ディレクトリなら `output/` です。`--out -` は標準出力に流します(`--json` と同時には使えません)。

### `avatar-id` が読むもの

バンドルに入っている VRChat のアバター ID (`avtr_` + UUID の 41 バイト) と、そのバンドルがどのプラットフォーム向けにビルドされたかを出します。ID は `PipelineManager` の `blueprintId` と、プレハブ / アセットの名前に入っているものです。アップロード時のスキャンがこれをアバターのレコードと突き合わせます。ID が無いバンドルは `none` で、エラーにはなりません(`--json` では `null`)。`set-avatar-id --clear` が書く nil UUID (`avtr_00000000-0000-0000-0000-000000000000`) も「ID が無い」として扱います。複数の ID を持つバンドルだけがエラー (終了コード 3) です。プラットフォームはシリアライズされたファイルのヘッダの `BuildTarget` (5 と 19 が Windows、13 が Android、9 が iOS) から読み、読めないときは `null` です。

`--json` は `bundle`、`avatarId`、`platform` (`windows` / `android` / `ios` / `null`) を返します。

### `set-avatar-id` が書き換えるもの

アバター ID と、それに付いて回る Unity のシリアライズファイル名 `CAB-` を書き換えます。この名前は `prefab-id-v1_<id>_<build>.prefab.unity3d` の MD4 なので、ID を変えると作り直しになります。ID も名前もどこでも同じ長さなので、バイト列のまま置き換え、レイアウトは動かしません。書き換えた中身は圧縮し直す前に検証し (古い ID と `CAB-` が残っていないこと、新しい ID が置き換えた数だけあること)、変えたブロックだけを圧縮し直します。

- `--out PATH` で書き先を決めます (`-` は標準出力。`--json` と同時には使えません)。省略すると入力の隣に `<new-id>.vrca`、その名前が既にあれば `<new-id> (2).vrca`、`(3)` … と進み、既存のファイルは上書きしません
- `--single-block` は Unity が書く 1 ブロックの LZMA にまとめます。付けなければ、元のブロックのうち中身が変わったものだけを圧縮し直します
- `--clear` は ID を消します。空文字を書くとバンドル名も `CAB-` の名前も長さが変わるので、代わりに nil UUID (`avtr_00000000-0000-0000-0000-000000000000`) を ID のあった場所に書きます。長さは 41 バイトのままで、`CAB-` の名前も作り直しになるものの、レイアウトは動かず、`avatar-id` は `none` と読みます。もう一度 ID を書けば元に戻ります (nil UUID のバンドルは書ける)。本当に ID の無いバンドルに ID を与えることはできません: 名前が長くなる分だけ後ろのオブジェクトがずれるので、書き換えではなく書き直しが要ります
- 新しい ID は作業の前に検証します (`not an avatar ID: ...`)。バンドルに ID が無い、複数ある、`CAB-` の名前が見つからない場合もエラーです

`--json` は `bundle`、`out`、`oldId`、`newId`、`oldCab`、`newCab`、`buildNumber`、`idReplacements`、`cabReplacements`、`cleared`、`singleBlock` を返します。

### `stats` が数えるもの

バンドルだけで VRChat のパフォーマンス統計を出し、公式の制限表から Performance Rank を決めます。VRChat のアカウントもネットワークも Unity も要りません。制限値は
<https://creators.vrchat.com/avatars/avatar-performance-ranking-system/>
(2026-12-11 取得、PC と mobile の 2 表)をそのまま写しています。

- 対象はアバターの一部だけです。バンドル内の `Avatar` のうち**いちばん外側で、配下の GameObject が最も多いもの**を選び、その `Transform` の部分木に付いているコンポーネントを数えます(Animator の位置は見ません)。`Avatar` が 1 つも無いときはバンドル全体を数え、`scope` を `bundle` にします(その旨を出力に出します)
- 無効な GameObject とコンポーネントも数えます(`m_IsActive` / `enabled` では絞りません)。公式の規則どおりです
- 三角形は、アバターのレンダラが使っているメッシュの `m_SubMeshes` の `indexCount / 3` の合計です。参照されていないメッシュは数えません
- `Bounds Size` はレンダラのローカル AABB を変換階層のワールド行列で包んだ和で、`WxHxD`(メートル)で出します
- `Bones` は `m_HumanDescription.m_Skeleton` とスキンメッシュの `m_Skin` の和集合(path_id で重複を除く)
- PhysBones は `m_Script` の指す `MonoScript` のクラス名が `VRCPhysBone` / `VRCPhysBoneCollider` の MonoBehaviour です。名前を解決できない MonoBehaviour は数を `unknownScripts` に出すだけで、推測はしません。効いている Transform は各ボーンの root の部分木から `ignoreTransforms` の部分木を除いたものです
- 制約は Unity の `*Constraint` と VRChat の `VRCParentConstraint` などをクラス名で拾い、`Constraint Depth` は制約された Transform の最長の連鎖です(環は打ち切ります)
- `Raycasts` は `m_Script` の指すクラス名が `VRCRaycast` の MonoBehaviour の数です。公式のページは光線の本数を数えるのかコンポーネントを数えるのかを書いていないので、コンポーネント数を採り、その解釈を `--json` の `assumptions` に出します。`VRCRaycast` は全プラットフォームで 1 アバター 80 個が上限(脚注 2)なので、超えたらテキスト出力に警告を 1 行出します
- `Total Cloth Vertices` は、`Cloth` コンポーネントが付いている GameObject の `SkinnedMeshRenderer` が使うメッシュの `m_VertexData.m_VertexCount` の合計です(`Cloth` 自身は頂点一覧を持ちません)

推定値は 3 つで、`--json` の `estimated` に並びます。

- `Texture Memory`: アバターのマテリアルが使うテクスチャごとに、バンドルに書かれた大きさ(`m_CompleteImageSize`、つまり取り込み済みのデータ量)を足します。Crunch 圧縮の形式は展開後の形式(DXT1 / DXT5 / ETC_RGB4 / ETC_RGBA8)で数えます。mip を持つテクスチャ(`m_MipCount > 1`)は 4/3 倍します。Unity が実際に確保する量の近似で、形式ごとの差(BC7 と DXT1 で 2 倍違う)は反映されません
- `PhysBones Collision Check Count`: 各ボーンの効いている Transform 数 × そのボーンの配下にあるコライダー数。VRChat は自前の数え方を公開していないので推定です。アバター全体のコライダー数で掛ける読み方も試しましたが、公式の順位と 126 通中 2 件ずれる(コライダーがボーンの外にあるアバターで、Medium / Poor を Very Poor に落としてしまう)ので採っていません
- `Forwarded Parameters`: アバターのコンポーネントが `parameter`(`m_Parameter`)に書いた名前を trim し、空を捨てて重複を消した数。たとえば PhysBones と Contacts が自分のパラメータ名を持ちます。VRChat はこの項目を定義していないので推定です

バンドルから読めないものは `null` にし、テキスト出力では「not readable from a bundle」と出します。VRChat 側の表情のデータが要る `Face Tracking Operations` だけです。

ランクは「最も悪い 1 項目」で決まります。ある項目が Excellent の上限以下なら Excellent、Excellent を超えて Good の上限以下なら Good、…、Poor の上限を超えたら Very Poor(上限なし)です。この数え方は、アカウントにあるアバター 15 体・PC と mobile の計 30 通りで VRChat 自身の順位と突き合わせてあります(一致)。`--json` は `scope`、`bundle`、`stats`、`estimated`、`assumptions`(定義を解釈して数えた項目と、その読み方の 1 行)、`ranks`(`pc` / `mobile`)、`worst`(最も悪い項目の名前)、`limits`(上の URL)、`unknownScripts` を返します。

```sh
vrchat-toolkit stats avatar.vrca --json
```

### `view` が描くもの

バンドルのシーングラフを歩き、`MeshRenderer` と `SkinnedMeshRenderer` を集めて、頂点を CPU でラスタライズします(Z バッファ、背面カリング、材質の色は `_Color` と `_ColorDim` から、無ければ既定色)。ライティングはキーライト・フィルライト・半球アンビエント・リムの 4 つで、テクスチャは貼りません。テクスチャと影とスキニングは無いので、形と色の確認用です。ウィンドウを開いたときはドラッグで回転、ホイールで拡大、`ViewPreset` (Front、Back、Left、Right など) に切り替えられます。

```sh
vrchat-toolkit view avatar.vrca --out out.png --width 480 --height 480 --json
```

`--json` は次を返します。`bundle`、`unityVersion`、`meshes`(メッシュの総数)、`activeMeshes`(実際に描いた数)、`submeshes`、`triangles`、`vertices`、`bounds`(`min`/`max`)、`width`、`height`、`png`(書いた先。`--out` があるときだけ)。

同じ入力と同じバイナリなら、PNG はバイト単位で同じになります。`--width` / `--height` は `--out` があるときだけ使え、既定は 960 です。範囲外(64 未満、960 超)はその範囲に丸めます。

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

`--json` の `restore` はレポートを 1 つの JSON で返します。キーは `bundleName`、`pathnameScheme`、`archive`(書いた `.unitypackage` の `path`、`bytes`、`sha256`、`entries`)、`totals`(`objects`、`assets`、`asAsset`、`inPrefab`、`rejected`)、`classes`(クラス別の件数)、`assets`(1 アセット 1 行)、`references`(`local`、`crossAsset`、`script`、`null`、`edges`、`dropped`)、`rejected`、`unresolved` です。`unresolved` は未対応のシェーダ (`missingShader`)、解決できなかったスクリプト (`unresolvedScript`)、捨てた参照の種類 (`droppedReference`) を持ちます。

## 出力契約

**標準出力にはデータだけを書きます。** `--json` なら JSON ドキュメント 1 つ、`restore --out -` なら生成したファイルのバイト列です。それ以外は書きません。人間が読むものはすべて標準エラー出力に出します。結果の要約、書き出したファイルの報告、進捗、警告、ログ、`--help`、`--version`、エラーメッセージがそれです。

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

### vrchat-toolkit-viewer

`crates/vrchat-toolkit-viewer` にあります。バンドルを読み、`Scene` を作り、PNG か窓に描くまでの一式です。ウィンドウ (`eframe`) はこのクレートの依存ですが、描画そのものは窓を必要としません。

- `load_scene_from_path(&Path) -> Result<Scene>` / `load_scene_from_bytes(&[u8], label: &str) -> Result<Scene>` — シーングラフを作る。`Scene` は `RenderSubMesh` (頂点、法線、三角形、材質の色) と `bounds`、`unity_version`、集計 (`meshes`、`submeshes`、`triangles`、`vertices`) を持つ
- `render_scene_to_png(&Scene, &Path, width: u32, height: u32)` / `render_scene_to_png_bytes(&Scene, width, height) -> Result<Vec<u8>>` — オフスクリーンで描く
- `render_file_to_png(path, &Path, width, height)` / `render_bytes_to_png(&[u8], label, &Path, width, height)` — 読むところから 1 回で
- `Camera`、`ViewPreset`、`RenderOptions` — 視点、プリセット (正面、横、背面など)、背景色とスーパーサンプリング
- `PreviewWindow`、`run_standalone(PathBuf)`、`run_scene(Scene, label: &str)` — 対話ウィンドウ
- `f16_to_f32(bits: u16) -> f32` — ハーフの頂点属性を読むため

レンダラは `unity-asset-io` の `Value` からシリアライズされたファイルを読みます。頂点の属性は `m_VertexData` のチャンネル (stream、offset、format、dimension) をたどって拾い、`f32`、`f16`、正規化した整数のどれでも読みます。型ツリーを持たないバンドルは、メッシュを読めないので `this bundle carries no type trees: its meshes cannot be read` で包まります(VRChat のアップロード済みアバターは型ツリーを持っています)。

### vrchat-toolkit-vrca

`crates/vrchat-toolkit-vrca` にあります。バンドル内のアバター ID を読むのと、`CAB-` の名前ごと書き換えるのを、バンドルのコンテナ (ブロックの圧縮と束ね方) まで含めて受け持ちます。

- `avatar_id(&[u8]) -> Result<String>` / `platform(&[u8]) -> Option<Platform>` — バンドルの ID と、ビルドされたプラットフォーム (`Platform::Windows` / `Android` / `Ios`)
- `is_avatar_id(&str) -> bool`、`cab_name(id, build_number) -> String` — ID の形と、`CAB-` + MD4 の名前
- `rewrite(&[u8], &Options) -> Result<(Vec<u8>, Report)>` — ID (`Options::new_id`、`None` なら読み直すだけ) と `CAB-` を書き換え、ブロックを組み直す。`Options::single_block` は 1 ブロックにまとめる、`Options::lzma_preset` は変えたブロックの圧縮の強さ (既定 2)
- `Report` — 古い / 新しい ID、`CAB-` の前後、ビルド番号、置き換えた数
- `fixtures` — テスト用にバンドルを組み立てる (`avatar_bundle()`、`android_avatar_bundle()`、`OLD`、`NEW`)

### vrchat-toolkit-vrc

`crates/vrchat-toolkit-vrc` にあります (`unity-asset` の `unity-asset-vrc` から移しました)。`VRCExpressionsMenu` のコントロールを型ツリー無しでバイト直読みし、1 つだけ切り出します。切り出すのは呼び手の判断で、このクレートは「どのコントロールを外すか」を決めません。バンドルの書き出しもしません (`unity_asset_io::Edit::bytes(file, path_id, body)` で差し替えて、書き出しは呼び手が行います)。

- `Menu::parse(path_id: i64, body: &[u8]) -> Result<Menu>` — `m_Controls` を歩き、コントロールごとに本文の中のバイト範囲を覚える。`Menu` は `path_id`、`name`、`controls` を持つ
- `Control` — `name`、`kind`、`parameter`、`sub_menu`、`start`、`end`。`CONTROL_SUBMENU` (103) は別のメニューを指すコントロールの型
- `without_control(body: &[u8], menu: &Menu, index: usize) -> Result<Vec<u8>>` — 1 つだけ抜いた本文。数を減らすだけで、ほかのフィールドはすべてインラインなのでオフセットを直す必要が無く、他のバイトは動かない
- `root_menu(&Bundle) -> Result<Option<(usize, i64)>>` — ルートのメニューを `(ファイルの位置, パス ID)` で返す。`VRCAvatarDescriptor` の `expressionsMenu` が指すもの、無ければどこからも指されていない唯一のメニュー。SDK の版でレイアウトが変わるので、記述子はフィールドをたどらずポインタの走査で読み、1 つに定まらないときは判定しない
- `fixtures` — テスト用にバンドルを組み立てる (`unity-asset-io` が解析した束だけを読み手が見る)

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

署名付きストレージ URL への `PUT` は 1 回だけで、再試行しません (`Request::once()`)。URL が 1 回限りだからです。

制限は次のとおりです。実 API はまだ叩いていません (テストは `127.0.0.1` の偽サーバ相手です)。署名そのもの (VRChat の署名) は呼び出し側が作って渡します。ページングは持っていません。型はアップロードで読み書きするフィールドだけで、それ以外は `Response::json::<T>()` で呼び出し側が決めます。

## ビルドとテスト

`unity-asset` を隣にチェックアウトしてから実行します。

```sh
cargo build --release
cargo test  --release
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

テストは 117 個あります (CLI 41、`vrchat-toolkit-api` 45、`vrchat-toolkit-restore` 3、`vrchat-toolkit-vrca` 12、`vrchat-toolkit-vrc` 12、`vrchat-toolkit-viewer` 4)。サンプルのバンドルを使うテストは、`/tmp/sm4task/sample_a.bundle` と `/tmp/sm4task/sample_b.bundle` が無い環境では自分を飛ばします。

リリースビルドは `lto = true`、`codegen-units = 1` です。

## CI

- `ci.yml`: `main` への push と pull request のたびに Windows、macOS、Linux でテストし、4 プラットフォーム (Linux x86_64、Linux aarch64、Windows x86_64、macOS arm64) をビルドします
- `release.yml`: タグ `v*` か手動実行でそのタグのリリースを作り、`main` への push では `latest` を更新します。成果物は macOS arm64、Windows x86_64、Linux x86_64、Linux aarch64 の 4 つで、macOS のものは自己署名し、それぞれに `.sha256` を添えます
- `security.yml`: 週次のセキュリティ保守。見つけたら `[security-fix]` のコミットを積みます

`ci.yml` と `release.yml` はどちらも、このリポジトリと `NaeCqde/unity-asset` を隣どうしにチェックアウトしてから cargo を実行します。
