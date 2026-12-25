# 説明と返信から実コードを見せる 実装計画

ブランチ `feat/explanation-code-links` で、承認済みの変更の合意書（Q1〜Q7）と画面の合意書を実装する順序と、
各ステップの完了条件を定める。収束したら削除する。

## 目的

説明と返信の図の要素からレビュー対象のコードを開けるようにし、実コードの抜粋をパーツとして置けるようにして、
どちらも書いた時点の行を出し続ける。

## 仕様

契約の本文はリンク先にある。この計画は本文を写さない。各ステップに入る前に、そのステップが挙げた節を読む。

- 変更の合意書: [explanation-code-links.md](../changes/explanation-code-links.md)（Q1〜Q7、`決定:` の行、作らないもの）
- 画面の合意書: [agreement.md](../../visual-check/explanation-code-links/agreement.md) と同じディレクトリの `sample/`
- [実コードを見せる](../spec/explanation-code.md)（主となる契約）
- [EXPLANATION](../spec/explanation.md)
- [共通パーツ](../spec/content-parts.md)
- [既存契約の改訂](../spec/explanation-contracts.md)
- [差分の表示](../spec/view.md)
- [送信と契約](../spec/output.md)
- [エージェントとのやりとり](../spec/agent-channel.md)
- [狭い画面](../spec/narrow.md)（`R-NARROW`。上の仕様から 1 段のリンク先。ステップ 8 が使う）
- 用語: [CONTEXT.md](../../CONTEXT.md)（抜粋、要素の参照、保存した行、outdated）

変更の合意書の Delegated にある `決定:` の行は決定済みで、要件と同じに扱う。選び直さない。

作業の前に `PROJECT.md` と `AGENTS.md` を読み、`AGENTS.md` のルーティング表が挙げるルールを読む。
コマンドはすべてリポジトリのルートで実行する。

## 進め方と理由

### 全体の構造

変更は、下から順に 4 つの層を通る。下の層が決める形を上の層が使うので、この順に作る。

1. ドメイン（`crates/kemi-core/src/domain/`）: パーツの形と構造の検証。純粋関数だけで、ファイルを読まない。
2. ソースとサーバ（`crates/kemi-core/src/source/`、`crates/kemi-server/`）: 受け取り時にファイルを読んで行の範囲を確認し、
   保存した行を作る。セッションに保存し、画面にだけ返す。
3. 契約の版の数字と配布物（スキル、README、CHANGELOG、context の補助）。
4. 画面（`web/`）: 抜粋の表示、図の要素の印、コードの面。

CLI（`src/agent.rs`）は JSON をそのままサーバへ送るので、受理と拒否の規則は CLI に書かない。
`--explanation`、`kemi explain`、`kemi reply` の 3 つの入口は、サーバの同じ検証を通す。
返信の入口は `--live` のレビューでも同じ `POST /a/<token>/reply`（`crates/kemi-server/src/api/agent.rs` の `reply_api`）で、
`--live` 専用の経路は無い。

### 設計上の制約（仕様から導いたもの。ステップで変えない）

- **保存した行は、パーツの値の外に持つ。** `Part`、`ExplanationBlock`、`ExplanationVersion` は serde でそのまま
  context・result・wait・引用の写し（`ExplanationQuote.block`）・outdated の比較（`block_outdated`）に流れる。
  これらの型の中に保存した行を入れると、[R-EXPLANATION-LINES](../spec/explanation-code.md#r-explanation-lines-行の確認と保存した行)
  の「result・wait・context の JSON、引用の写し、outdated の比較には入れない」が崩れる。
  同じ理由で、context の `references.code` の項目（`CodeReferenceEntry`）にもフィールドを足さない。
  持ち方（説明版ごと、返信・発言ごとに、参照の場所から引ける形）は実装に任せる。
- **保存した行は 2 つの容量にだけ数える。** 数えるのは、その説明（またはその返信・発言）の文字列値合計と、追加保存部分の合計
  （16,777,216 バイト）。数えないのは、説明の正準 JSON サイズと説明本文履歴の合計（8,388,608 バイト）。
  いまの `history_candidate`（`domain/explanation.rs`）と `additional_saved_size`（`session/format.rs`）は、
  同じ直列化から両方の合計を出している。保存した行を足すときに、この 2 つの数え方を分ける。
- **`element_references` のキーの順は内容の違いにしない。** JSON のオブジェクトなので、outdated の比較でキー順を無視する
  （[R-EXPLANATION-COMMENT](../spec/explanation.md#r-explanation-comment-対象と更新後の会話) の「キー順の違いは無視する」）。
  各キーの配列の順は内容の違いになる。
- **`web/assets/diagrams/` は書き換えない**（`types.js` を含む）。図の要素の印と押下は `web/assets/views/diagrams/` で扱う。
  `sequence` の message は、描いた SVG に ID を持たない（`data-message-label` と `data-message` は値が `true` だけ）。
  message と描いた要素の対応は、描く順（events の順。`alt` と `loop` の中の message を含む）だけで取れる。
  `excerpt`、`element_references`、message の `id` の型は、`diagrams/types.js` の外に書く（`npx tsc -p web --noEmit` を通す）。
- **コードの面は、どの見方からも開く。** 会話パネルの返信の中の図からも開くので、`features/explanation/` や `live` を含むパスには置かない。
  feature を足すときは、`PROJECT.md` の features の順番の行と、`web/index.html` の `modulepreload` の一覧を直す
  （`web/assets/layers.test.js` がこの 2 つを確かめる）。

### いまの動きから変わるもの（元へ戻さない）

- コミットの範囲・作業ツリー・ステージで、行を指す参照が `line count is unknown for this display version` で拒否される動き。
  行数が null のエントリは、受け取り時に読んで確認するようになる（Q3）。内容を読み込まないエントリ（バイナリ、内容を省いたファイル）への
  行参照は、いまと同じ理由で拒否のまま。`tests/e2e/explanation.rs` の
  `resumed_context_keeps_skipped_files_present_but_does_not_offer_line_references` が見る「context の行数は null」は変わらない。
- `web/assets/explanation-model.js` の `resolveCodeReference` は、行数が整数でないと利用不可にしている。
  行数が null であることは、解決できない理由にしなくなる（ブロックの参照の移動にも効く）。
  `scripts/test-explanation-view.mjs` の `Code skip.txt:1–1 (new)` の場面（内容を省いたファイル）は理由を出すまま。
- grid 図の、長いラベルの node を押して全文を開閉する動き（仮の答え A6）。

### 仮の答え

承認済みの文書が決めていない判断を、根拠の強い答えで埋めた。実装はこのとおりに作る。覆す条件は、利用者がそう言ったとき。

| # | 選んだこと | 理由 | 覆す条件 |
|---|---|---|---|
| A1 | 受け取り時に読む範囲。ブロックの `references` の行参照は指された側だけを読む。抜粋と要素の参照は、指されたエントリの両側を読む | 保存した行は旧側と新側を対応付けた差分の行で、片側だけでは作れない（R-EXPLANATION-LINES）。「指された側だけ」は確認のための読み取りの規則と読んだ | 「抜粋も片側だけを読み、反対側の行は保存しない」と決め直す |
| A2 | 確認できない参照の理由の文言。内容を読み込まないエントリは、いまと同じ `line count is unknown for this display version`。読み取りの失敗は `referenced content cannot be read`。一覧がまだ利用できないグループ単位は `reference list is not ready for this display version`（context の拒否と同じ文言） | 1 つ目は「いまの規則のまま」の決定。3 つ目は「context を拒否するのと同じ条件」。2 つ目は新しい文言で、既存の理由と同じ書き方にした | 文言を指定する |
| A3 | A2 の結果、コミットの範囲で起動時に `--explanation` を渡すと、起動時の単位でない側（例: 起動が Final state のときの `commit`）を指す行参照・抜粋・要素の参照は拒否される（起動時は反対の単位の一覧がまだ無い）。全ファイル参照は、いまどおり受理する | 仕様が、一覧がまだ利用できない単位を指す参照を拒否と決めている。いまも同じ参照は別の理由で拒否している | 「起動時に反対の単位の一覧を作ってから確認する」と決め直す |
| A4 | `element_references` が空のオブジェクト `{}` の図は受理し、省略した図とは別の内容として扱う | 仕様が拒否に挙げるのは、図にない ID、空の配列、Page 参照、全ファイル参照だけ。省略と明示を別内容にする既存の規則に合う | 「空のオブジェクトも拒否する」と決め直す |
| A5 | 参照が 2 個以上の要素に添える数は、上付きの数字（`‹›²`〜`‹›⁸`） | 画面の合意書が `‹›²` と書いている。上限は 8 個 | 数の書き方を指定する |
| A6 | grid の長いラベルの node。参照を持つ node は、押すとコードの面を開き、全文の開閉はしない（全文はポインタを乗せたときと面の見出しで読める）。参照のない node は、いまの開閉をそのまま残す | 決定が「押す操作とぶつからないようにする」と書いている。参照のない node の開閉を消すのは、この変更の範囲の外。「参照のない要素は押せない」は、コードを開く操作と `‹›` が無いことと読んだ | 「参照のない node の開閉もやめる」と決め直す |
| A7 | 返信・発言の抜粋と面の `Open in Code` は、読んでいる説明が無くても使える。`Back to explanation` を出すのは、EXPLANATION の見方から移ったときだけ | 仕様の遷移の図に「Conversation の返信 → 抜粋の Open in Code → Code」がある。いまの `followExplanationReference` は読んでいる説明が無いと何もしない。戻る先が説明でない移動に `Back to explanation` は合わない | 「Page の見方から移ったときも戻る操作を出す」と決め直す |
| A8 | 返信の受け取りで、ファイルを読んでいる間にサーバの差分表示版が変わったら、説明の更新と同じく 409 で拒否する（`display version changed during reference validation; retrieve context and retry`） | 確認したメタデータと保存する行の世代をそろえる。説明の更新がすでに同じ扱い | 「読んだ時点の行で受理する」と決め直す |
| A9 | 保存した行を加えて文字列値合計の上限を超えたときの対象フィールドは、文書の順に足していって最初に上限を超えさせた参照の場所。説明では `blocks[i].part.reference` と `blocks[i].part.element_references.<要素のID>[k]`（`i` は既存のエラーと同じ、全節を通したブロックの番号）。返信・発言では、その書き込みの parts のエラーが既に使っている接頭辞に `.reference` か `.element_references.<要素のID>[k]` を続ける | 仕様の例が `blocks[1].part.reference`。どの参照を示すかは書いていない | 示す参照か、パスの書き方を指定する |
| A10 | 版 5 のセッションで、抜粋か要素の参照に対応する保存した行が欠けているものは、壊れたセッションとして拒否する | 保存した行の無い抜粋は表示できない。版 4 の壊れた説明履歴を拒否する既存の扱いに合う | 「欠けていたら空の抜粋として読む」と決め直す |
| A11 | `PROJECT.md` の「CLI と JSON の契約を変えるコミットで、スキルと README も同時に直す」は、契約の版の数字を上げるコミット（ステップ 5）でスキル・README・CHANGELOG を直すことで満たす。ステップ 1〜4 のコミットは、版の数字を上げる前の途中の状態 | スキルは版の数字で読み手を止める。版を上げるコミットと同時なら、スキルが知らない形を版 4 として配る版は出ない。ブランチの途中のコミットは配布しない | 「1 つのコミットにまとめる」と決め直す（そのときはステップ 1〜5 をまとめる） |
| A12 | コードを出す列の幅の下限と上限は、Conversation の幅と同じ規則にする。覚える場所は Conversation の幅とは別のキー | 仕様は初期幅（420px）と「別々に覚える」だけを決めている。同じ列なので同じ範囲にした | 幅の範囲を指定する |
| A13 | 保存した行といまの行が「同じ」とは、行の数と、各行の種類・旧側と新側の行番号・本文がすべて同じこと。指した側の行が同じでも、反対側の行番号だけがずれれば `Outdated` になる | 仕様が、保存した行の各行を「種類、旧側と新側の行番号、本文」と決め、それと比べると書いている。比べる項目を減らす根拠が無い | 「指した側の行番号と本文だけを比べる」と決め直す |
| A14 | スキルの context の補助は版 4 だけを読み、版 3 の context は拒否する | いまの補助が受け付ける版は 1 つ（3 だけ）。知らない契約の版を推測で読まない約束に合わせ、スキルと本体を一緒に更新する案内とそろえた | 「版 3 と版 4 の両方を読む」と決め直す |

### 検証の考え方

- 受理・拒否・保存した値・版は `cargo test`。ドメインは純粋関数の単体テスト、サーバは `crates/kemi-server/tests/server/`、
  CLI からの終了コードと stderr は `tests/e2e/`。
- 画面の操作は、実バイナリのブラウザ検査（`scripts/test-explanation-view.mjs` に場面を足す）。
  `Prev` / `Next` の順と端のような純粋な読みは `node --test web`。
- レイアウトと見た目は、画面の合意書の比較（ステップ 6 と 10）。
- テストは 1 つの振る舞いに 1 つ。すでに成り立っている条件のためのテストは足さない。

## 変更の範囲

| 場所 | 変えるもの |
|---|---|
| `crates/kemi-core/src/domain/` | `parts.rs`、`parts_validation.rs`、`explanation.rs`、`submit.rs`（版の数字）、保存した行の純粋な読み（置き場所は任せる） |
| `crates/kemi-core/src/parts/`、`crates/kemi-core/src/source/` | 返信の内容の検証、エントリの片側を読む手段 |
| `crates/kemi-core/src/session/` | セッション形式の版 5（`encoding.rs`、`format.rs`、`format/`、`store/tests/`） |
| `crates/kemi-server/src/` | `explanation.rs`、`api/explanation.rs`、`api/agent.rs`、`api/json.rs`、`api/comments.rs`、`api.rs`（画面用の応答）、`serve.rs` |
| `crates/kemi-server/tests/`、`tests/e2e/` | テスト |
| `web/assets/`、`web/index.html` | 抜粋の表示、図の要素の印、コードの面、CSS、`modulepreload` |
| `scripts/test-explanation-view.mjs`、`scripts/lib/` | ブラウザ検査の場面 |
| `skills/kemi/`、`tests/test_context_summary.py`、`README.md`、`README-ja.md`、`CHANGELOG.md` | 配布物 |
| `PROJECT.md` | features の順番の行、ブラウザ検査の引数の説明（変えたときだけ） |
| `visual-check/explanation-code-links/` | `check/`、`evidence/`、`removal.md`（`agreement.md` と `sample/` は変えない） |

`docs/spec/`、`CONTEXT.md`、`docs/changes/explanation-code-links.md`、`visual-check/explanation-code-links/agreement.md`、
`visual-check/explanation-code-links/sample/` は承認済みで、変えない。`web/assets/diagrams/` も変えない。

## ステップの順序と前提

| ステップ | 作るもの | 前提 |
|---|---|---|
| 1 | パーツの形と構造の検証（ドメイン） | なし |
| 2 | 保存した行の純粋な読みと容量の数え方（ドメイン） | 1 |
| 3 | 受け取り時の確認と保存した行の読み取り（説明の起動時・更新、返信） | 1、2 |
| 4 | セッション形式の版 5、画面への応答、エージェントへ返す JSON に入れないこと | 3 |
| 5 | 契約の版の数字、スキル、README、CHANGELOG、context の補助 | 4 |
| 6 | 画面の比較の検査（`check/`） | なし（画面を作る前に置く。5 までと並べてよい） |
| 7 | 抜粋の表示と `Outdated`、`Open in Code` | 4、6 |
| 8 | 図の要素の印とコードの面（広い画面と狭い画面） | 7 |
| 9 | 返信の中の図から開く面と、Code・Page の見方での列の交代 | 8 |
| 10 | 画面の証跡、受け取りにかかる時間の計測、全体の確認 | 1〜9 |

ステップ 6 を画面より先に置くのは、比較の検査を画面の実装より前にコミットする決まり（下のステップ 6）のため。
ステップ 5 をサーバの後、画面の前に置くのは、スキルが説明する動きがサーバで成り立ってから版の数字を上げるため（A11）。
画面（7〜9）は版の数字に依存しない。

各ステップの終わりにコミットする（`ba0918-commit`。日本語、`<type>: <subject>`、`git add <path>` で個別にステージ）。

---

## ステップ 1 — パーツの形と構造の検証

目的: `excerpt`、`element_references`、message の `id` を、型と構造の検証で受理・拒否できるようにする。
仕様: [R-EXPLANATION-EXCERPT](../spec/explanation-code.md#r-explanation-excerpt-抜粋のパーツ)、
[R-EXPLANATION-ELEMENT](../spec/explanation-code.md#r-explanation-element-図の要素の参照)、
[R-CONTENT-DIAGRAM](../spec/content-parts.md#r-content-diagram-図の型と描画)、
[R-CONTENT-LIMIT](../spec/content-parts.md#r-content-limit-上限)、
[R-EXPLANATION-COMMENT](../spec/explanation.md#r-explanation-comment-対象と更新後の会話)（`selection` の拒否、outdated の比較）。
前提: なし。
変えてよい場所: `crates/kemi-core/src/domain/`、`crates/kemi-core/src/parts/`。

作るもの:

- `excerpt` のパーツ。`reference` は行の範囲を持つ Code 参照 1 つ。Page 参照と、行の両端が null の参照は拒否。
  知らないフィールド（`body` など）は、ほかのパーツと同じく拒否。`title` は `code` パーツの `title` と同じ規則。
- 図の 3 種類（`diagram`・`sequence`・`flow`）の任意の `element_references`。キーは図にある要素の ID
  （`sequence` は message の `id`、`flow` は node の `id`、grid は `source` で定義した node の ID）。
  値は 1〜8 個の、行の範囲を持つ Code 参照。空のオブジェクトは受理する（A4）。
- `sequence` の message の任意の `id`。形は既存の ID の検証と同じ。1 つの図の中で一意（`alt` と `loop` の中を含む）。
- 抜粋のブロックへの `selection` 付きコメントの拒否（`validate_selection`）。
- 参照の `unit` の形（コミットの範囲なら `file` / `commit`、それ以外は null）は、ステップ 3 でメタデータと一緒に確かめる。

`ExplanationReference` はいま `domain/explanation.rs` にあり、`explanation.rs` が `parts.rs` を使う向き。
`Part` が Code 参照を持つので、型の置き場所を動かす必要がある。置き場所は任せる（依存の向きを一方向に保つ）。

完了条件: 下のテストが通り、`scripts/check-domain-purity.sh` が通る。
示し方: test（RED → GREEN → REFACTOR）。`cargo test -p kemi-core`。

- `excerpt_requires_a_code_reference_with_both_line_bounds`（両端 null、Page 参照、`body` 付きの拒否と、行の範囲つきの受理）
- `element_references_accept_ids_of_each_diagram_kind`（3 種類の図での受理）
- `element_references_refuse_unknown_ids_empty_lists_whole_file_and_page_references`
- `element_references_accept_eight_references_and_refuse_nine`
- `sequence_message_ids_are_unique_across_alt_and_loop_frames`
- `changing_one_element_reference_makes_the_diagram_comment_outdated_and_key_order_does_not`
- `selection_is_refused_on_an_excerpt_block`

実装に任せること: 型の名前と置き場所、検証の関数の分け方、エラーの `PartRule` の足し方（文言は既存の書き方に合わせる）。
止めて戻す条件: なし。

## ステップ 2 — 保存した行の純粋な読みと容量の数え方

目的: 差分の行から保存した行を切り出す規則と、保存した行を含めた上限の判定を、ファイルを読まない純粋関数にする。
仕様: [R-EXPLANATION-LINES](../spec/explanation-code.md#r-explanation-lines-行の確認と保存した行)、
[R-CONTENT-LIMIT](../spec/content-parts.md#r-content-limit-上限)。
前提: ステップ 1。
変えてよい場所: `crates/kemi-core/src/domain/`。

作るもの:

- 旧側と新側の行（`domain/content.rs` の `lines` の結果）と、側・行の範囲から、保存した行を返す関数。
  行の対応付けは既存の `domain/diff.rs` の `align` を使い、新しい差分の計算を書かない。
  指した側の行番号が範囲に入る最初の行から最後の行までの連続した行で、間にある反対側だけの行を含む。
  各行は、種類（変更なし・追加・削除）、旧側と新側の行番号、本文を持つ。
- 範囲の終わりがその側の行数を超えるときの失敗（`line range is outside this display version`）。
- 保存した行と、同じ範囲をいまの内容から読んだ行が同じかの判定（A13）。`Outdated` の印はこの判定で決まる。置き場所（Rust か、`web/assets/` の純粋なモデル）は任せるが、単体テストを付ける。
- 保存した行の本文のバイト数を、説明（または返信・発言）の文字列値合計に足して上限を判定する関数。
  超えたときの対象フィールドは A9 のとおり。

完了条件: 下のテストが通る。
示し方: test。`cargo test -p kemi-core`（判定を `web/assets/` に置いたなら、その分は `node --test web`）。

- `saved_lines_for_new_lines_10_to_12_include_the_deleted_line_between_them`（仕様の成功条件の 4 行）
- `saved_lines_of_an_unchanged_range_are_only_unchanged_lines`
- `a_range_ending_one_line_past_the_side_is_refused`
- `saved_lines_differ_when_a_line_is_inserted_before_the_range_and_match_again_when_it_is_removed`
- `saved_line_text_counts_toward_the_string_total_and_one_byte_over_names_the_reference`
- `saved_line_text_does_not_count_toward_the_canonical_json_size_or_the_history_total`

実装に任せること: 関数と型の名前、置くファイル。
止めて戻す条件: なし。

## ステップ 3 — 受け取り時の確認と保存した行の読み取り

目的: 説明（起動時と更新）と返信・発言を受け取るときに、行を指されたエントリだけを読んで範囲を確認し、
抜粋と要素の参照の保存した行を作る。
仕様: [R-EXPLANATION-LINES](../spec/explanation-code.md#r-explanation-lines-行の確認と保存した行)、
[R-EXPLANATION-DOCUMENT](../spec/explanation.md#r-explanation-document-説明の構造)、
[R-EXPLANATION-CLI](../spec/explanation-contracts.md#r-explanation-cli-初期投入と全体更新)、
[R-AGENT-WRITE](../spec/agent-channel.md#r-agent-write-reply-の入力と上限)。変更の合意書の Q1・Q3・Q4。
前提: ステップ 1、2。
変えてよい場所: `crates/kemi-core/src/domain/explanation.rs`、`crates/kemi-core/src/parts/`、`crates/kemi-core/src/source/`、
`crates/kemi-server/src/`、`crates/kemi-server/tests/`、`tests/e2e/`。

いまの検証が通っていない経路。ここを通すのがこのステップの中身:

- `validate_references`（`domain/explanation.rs`）はブロックの `references` だけを回り、現在の基点でないと対象を確かめない。
  抜粋と要素の参照は、基点によらず現在のメタデータで確かめる。
- `update_references` と `explain`（`crates/kemi-server/src/api/explanation.rs`）は、旧基点のとき参照の一覧を空にしている。
  抜粋か要素の参照があれば、旧基点でも現在の一覧を引く。
- `unit_code_references`（`ExplanationDocument`）はブロックの `references` だけを返す。反対の単位の一覧がまだ無いとき、
  抜粋と要素の参照がその単位を指していれば拒否する（A2、A3）。全ファイル参照だけは、いまどおり `select_references` で確かめる。
- 返信・発言（`reply_api` と `kemi_core::parts::validate_content`）は、参照を確かめる相手を持っていない。
  返信・発言の中の抜粋と要素の参照を、サーバの現在のメタデータで確かめる。
  1 件でも誤りがあれば 1 件も書かない既存の規則を保つ。
- 起動時（`crates/kemi-server/src/explanation.rs` の `initial_history`）も同じ確認をする。
  失敗したらレビューを公開せず、終了コード 2（既存の `ServerError::Stopped` の経路）。

読み取りの規則:

- ブロックの `references` の行参照。メタデータに行数があるエントリは、その行数で確認して読まない（manifest など。いまどおり）。
  行数が null のエントリは、指された側だけを読んで確認する（A1）。
- 抜粋と要素の参照。保存した行を作るので、メタデータに行数があってもなくても、指されたエントリの両側を読む（A1）。
- 片側だけを読む手段は `ReviewSource` に足す（`source/plan.rs` の `PlanStore` は側ごとの参照を持っている）。
  既存の `content` で両側を読んで片方を捨てる実装にしない。ほかのソースを包むソース
  （`source/focus.rs` の `FocusSource`、`source/live.rs` の `LiveSource`、`source/mod.rs` の `SourceSlot`）は、
  `reference_metadata` と同じく、足したメソッドを中のソースへ明示して渡す。trait の既定の実装に落ちると、
  `--focus` や `--live` のレビューでだけ両側を読む動きになり、テストの差し替えでは見つからない。
- 上限。読んだ保存した行の本文を、その説明（またはその返信・発言）の文字列値合計に足して判定する（ステップ 2 の関数）。
  超えたら、理由と対象フィールド（A9）を示して全体を拒否する。説明の起動時・更新と返信の 3 つの経路すべてで行う。
- 行を指されていないエントリは読まない。同じエントリを指す参照が複数あるときのまとめ方は任せる。
- 読んでも、context が返す行数は null のまま（読んだ行数をメタデータへ書き戻さない）。
- 内容を読み込まないエントリ、読み取りの失敗、一覧がまだ利用できない単位は、A2 の文言で全体を拒否する。
- ファイルの読み取りは、説明の更新がいま `select_references` を呼ぶのと同じく、ロックの外（`spawn_blocking`）で行う。
  読んでいる間に差分表示版が変わったら 409（説明は既存、返信は A8）。
- 復元したレビューでは、そのレビューがコードの表示に使う内容から読む。`state.sources.current()` を通せば、
  非 live の復元では凍結した写し（`FrozenSource`）になる。

完了条件: 下のテストが通る。
示し方: test。`cargo test`（サーバのテストは `crates/kemi-server/tests/server/explanation.rs` と `conversation.rs`、
読み取りを数える差し替えは `crates/kemi-server/tests/server.rs` の `CountingSource` を広げて使う）。

- `line_references_on_entries_without_line_counts_are_confirmed_by_reading_only_the_pointed_entries`
  （読んだエントリと側を数える。行を指されていないファイルは 0 回。ブロックの参照は指された側だけ）
- `excerpts_and_element_references_are_confirmed_against_current_metadata_even_for_an_old_base`
- `an_excerpt_on_a_binary_or_skipped_entry_or_an_unready_unit_is_refused_with_its_reason`
- `a_reply_with_an_excerpt_is_accepted_and_one_bad_reference_writes_nothing`
- `context_line_counts_stay_null_after_an_excerpt_was_read`
- `saved_lines_that_push_an_explanation_or_a_reply_one_byte_over_the_string_total_are_refused_with_the_reference_path`
  （上限ちょうどは受理。1 バイト超えると、説明と返信のそれぞれで、理由と対象フィールドを示して拒否し、何も保存しない）
- `line_references_are_read_one_side_under_focus_and_live_sources`（包むソース越しでも、ブロックの参照は指された側だけを読む）
- `a_resumed_review_reads_new_excerpts_from_its_frozen_copy`
- e2e（`tests/e2e/explanation.rs`）: `a_commit_range_accepts_line_references_and_refuses_a_range_one_line_past_the_end_before_publication`
  （コミットの範囲で受理。終わりを 1 大きくすると stderr に `line range is outside this display version`、終了コード 2、URL を出さない。
  同じテストで `kemi explain` と `kemi reply` の受理も見る）

既存の `initial_opposite_unit_references_refuse_wrong_group_path_side_and_unknown_lines_before_publication` は、
拒否のまま通る（反対の単位を指す行参照は A3 のとおり拒否）。理由の文言は A2 に変わるので、文言を見ている箇所があれば直す。

実装に任せること: 読み取りをまとめる単位、`ReviewSource` に足すメソッドの名前と形、エラーの型の足し方。
止めて戻す条件: あるソース（git、作業ツリー、manifest、凍結、`--live`）で片側だけを読む手段が作れないとき。
理由を付けて戻す（A1 の読み方が成り立たない）。

## ステップ 4 — セッション形式の版 5、画面への応答、返す JSON

目的: 保存した行を説明版ごと・返信と発言ごとにセッションへ保存して復元し、画面にだけ返す。
仕様: [R-EXPLANATION-LINES](../spec/explanation-code.md#r-explanation-lines-行の確認と保存した行)、
[R-EXPLANATION-CODE-VERSION](../spec/explanation-code.md#r-explanation-code-version-契約の版)、
[R-EXPLANATION-SESSION](../spec/explanation-contracts.md#r-explanation-session-保存と復元)、
[R-CONTENT-LIMIT](../spec/content-parts.md#r-content-limit-上限)。変更の合意書の Q4・Q6。
前提: ステップ 3。
変えてよい場所: `crates/kemi-core/src/session/`、`crates/kemi-core/src/domain/`、`crates/kemi-server/src/`、
`crates/kemi-server/tests/`、`tests/e2e/`。

順序: **形式を変える前に、版 4 の固定のセッションのテストを書く。** `crates/kemi-core/src/session/store/tests/versions.rs` の
`fixed_version_three_plain_session_is_supplemented_and_first_written_as_four_without_timestamp_or_payload_changes` と同じ作りで、
版 4 の meta を文字列の定数として固定し（説明、説明コメント、parts の返信を含むもの）、`encode_session(4, …)` で置く。
いまのコードで読めることを確かめてから、形式を変える。

作るもの:

- セッション形式は版 5 を書き、版 2〜5 を読む（`session/encoding.rs` の `VERSION` と `is_readable`）。
  版 5 は版 4 の内容に保存した行を加える。読み込みだけでは旧ファイルを書き換えない。
- 保存した行は説明版ごとに持つ。古い説明版を外すとき（`history_candidate`）、その版の保存した行も外す。
  説明コメントが指す版は、いまどおり外さない（スレッドの引用の抜粋が、その版の保存した行を出すため）。
- 追加保存部分の合計に保存した行を数え、説明本文履歴の合計と正準 JSON サイズには数えない（設計上の制約の 2 つ目）。
- 画面への応答に保存した行を載せる。説明版の取得（`api/explanation.rs` の `get_version`）と、
  会話の応答（`api/json.rs` の `page_comment_json`、`page_message_json`）。
- 画面が、自分の一覧で解決したエントリについて、同じ範囲の行をいまの内容から読むための応答。形は任せる。
  ファイルの内容を読む経路は、既存の `file_id` から引く経路だけを使う（入力のパスから任意のファイルを読まない）。
  色付けは表示のときに行い、できなければ無地で返す。
- result、wait（`agent_event_json`）、context、説明コメントの引用の写しには保存した行を載せない。
- 版 5 で、抜粋か要素の参照に対応する保存した行が欠けたセッションは、壊れたセッションとして拒否する（A10）。

完了条件: 下のテストが通る。
示し方: test。`cargo test`。

- `fixed_version_four_session_is_read_and_first_written_as_five`（`store/tests/versions.rs`。固定のバイト列）
- `version_five_restores_the_saved_lines_of_explanations_replies_and_messages`
- `a_version_five_session_missing_saved_lines_for_an_excerpt_is_corrupt`
- 知らない版の拒否は、既存の `session_of_a_version_without_a_reader_is_unsupported_and_reported`（版 99）と
  `only_sessions_of_an_unreadable_version_are_reported`（版 1）が見ている。読める版の範囲を 2〜5 にしても通ることを確かめる。
  テストは足さない。
- `saved_lines_count_toward_the_additional_saved_total_and_not_the_history_total`
- `saved_lines_are_absent_from_result_wait_context_and_the_comment_quote`（サーバのテスト。同じレビューの 4 つの JSON を見る）
- `a_comment_on_a_revision_one_excerpt_keeps_revision_one_lines_after_revision_two_reads_new_ones`
  （版 1 の抜粋にコメント、コードを変えて版 2 を受け取る。画面への応答で、版 2 の保存した行と、コメントの元の版 1 の保存した行が別）
- e2e（`tests/e2e/explanation.rs`）: `suspended_excerpts_show_the_same_saved_lines_after_resume`
  （抜粋を含む説明と返信を保留して復元し、画面への応答の保存した行が同じ）

既存の版 4 を期待するテスト（`…first_written_as_four…`、`version_four_process_resume_…` など）は、書く版の期待を 5 に直す。
テスト名に版の数字があれば名前も直す。

実装に任せること: セッションの中での保存した行の持ち方、画面への応答の形と URL、いまの行を返す応答が比較まで行うかどうか。
止めて戻す条件: 版 4 の固定のセッションが、形式を変える前のコードで読めないとき（固定した値の作りが違う）。

## ステップ 5 — 契約の版の数字と配布物

目的: result と wait を版 5、context を版 4 にし、スキル・README・CHANGELOG・context の補助を同じコミットで合わせる。
仕様: [R-EXPLANATION-CODE-VERSION](../spec/explanation-code.md#r-explanation-code-version-契約の版)、
[R-EXPLANATION-RESULT](../spec/explanation-contracts.md#r-explanation-result-resultとwaitの版4)、
[R-EXPLANATION-CLI](../spec/explanation-contracts.md#r-explanation-cli-初期投入と全体更新)、
[R-SUBMIT](../spec/output.md#r-submit-送信と契約)、[R-RESULT](../spec/output.md#r-result-結果ファイル)、
[R-AGENT-EVENTS](../spec/agent-channel.md#r-agent-events-wait-が返す-json)。変更の合意書の Q6・Q7。
前提: ステップ 4。
変えてよい場所: `crates/kemi-core/src/domain/submit.rs`（`RESULT_CONTRACT_VERSION`）、`crates/kemi-core/src/domain/explanation.rs`
（`CONTEXT_CONTRACT_VERSION`）、`src/agent.rs` のテスト、`tests/e2e/`、`skills/kemi/`、`tests/test_context_summary.py`、
`README.md`、`README-ja.md`、`CHANGELOG.md`。

作るもの:

- 版の数字。過去の結果を `--result` で出すときは、保存時の文字列のまま（版 1〜4 を書き換えない）。
- スキル（`skills/kemi/SKILL.md` と `skills/kemi/references/` の `explanation.md`、`explanation-update.md`、
  `explanation-writing.md`、`conversation.md`、`results.md`）。書くこと: `excerpt` の形、`element_references` の形、
  message の `id`、git の入力でも行を指せること、result と wait の版 5、context の版 4。
  「行数が分からないときは行の両端を null にする」「行参照には行数が要る」「起動時に `line count is unknown…` で拒否する」
  という、いまの記述を直す。書き方の例は、変更の合意書が言う「利用者が確認した使用例の形」
  （`element_references` は要素の ID から参照の配列への表）に合わせる。
  図を優先させる規則や、執筆の指示のそのほかの直しは足さない（作らないもの）。
- スキルの context の補助 `skills/kemi/scripts/context_summary.py` が版 4 を読む。版 3 は読まない（A14）。
- `README.md` と `README-ja.md` の該当箇所（構成と内容をそろえる）。
- `CHANGELOG.md` の `[Unreleased]` に、追加した機能と版の変更、スキルと本体を一緒に更新する案内。
  版の番号を上げてタグを打つことはしない。

完了条件: 下のテストと検査が通る。スキル・README の内容が契約と合っていることは、レビューで見る（機械検査は無い）。
示し方: test。

- e2e: 既存の版を見るテスト（`a_session_saved_by_a_version_three_kemi_submits_version_four_without_explanation_versions`、
  `a_result_and_its_wait_without_explanation_comments_carry_no_explanation_versions`、
  `initial_explanation_and_cli_context_update_roundtrip` など）の期待を、result と wait は 5、context は 4 に直す。
  テスト名に版の数字があれば名前も直す。説明のないレビューと抜粋のない説明でも 5 と 4 であることは、これらが見る。
- `python3 -m unittest discover -s tests -p 'test_context_summary.py'`（版 4 を読み、版 3 を拒否する）
- `scripts/check-skill-format.sh`、`scripts/check-skill-frontmatter.sh`

実装に任せること: スキルと README の文の組み立て。
止めて戻す条件: `scripts/check-skill-format.sh` が要る uv が無く、入れられないとき（検査できなかったと報告して先へ進む）。

## ステップ 6 — 画面の比較の検査

目的: 画面の合意書の、見た目まで合意した 4 つの画面について、見本と作った画面を機械で比べる検査を、画面を作る前に置く。
仕様: [画面の合意書](../../visual-check/explanation-code-links/agreement.md) の 4 つの節。
前提: なし。
変えてよい場所: `visual-check/explanation-code-links/check/`、`visual-check/explanation-code-links/removal.md`、
検査だけのために要るファイル（`removal.md` に書く）。

作るもの（`ba0918-implement` スキルの `references/screens.md` の決まりに従う。そちらが優先）:

- `check/` に置く比較の検査。画面ごとに、見本（`sample/layout.html`）を同じ環境で描き直し、
  同じ内容・同じ幅（1280、1000、390。light と dark）で作った画面を描いて、`sample/` の画像と機械で比べ、
  画素の違いを `evidence/` に書く。違いを報告する検査で、RED → GREEN は無い。
- 見本と同じ内容を作った画面に出すための入力（説明の JSON と、指すファイル）。見本の内容は仮の内容なので、
  見本の HTML から読み取って用意する。
- `removal.md`（合意書のディレクトリの外に作ったもの、変えたもの。無くても空で置く）。
- 製品のコードから、合意書のディレクトリの下のファイルを参照しない。

完了条件: `check/` と `removal.md` がコミットされ、検査が見本の描き直しまで走る（作った画面はまだ無い）。
示し方: check。検査のコマンドを `check/` の中の説明に書き、実行して、見本の描き直しと `sample/` の画像の違いを報告する。
実装に任せること: 画像を撮る道具と比べる道具（既存の `scripts/lib/browser.mjs` と `scripts/lib/png.mjs` が使える。選んだものを報告する）。
止めて戻す条件: なし。

## ステップ 7 — 抜粋の表示と Outdated、Open in Code

目的: 抜粋のブロックを、説明・会話パネルの返信と発言・スレッドの引用に出す。
仕様: [R-EXPLANATION-EXCERPT](../spec/explanation-code.md#r-explanation-excerpt-抜粋のパーツ)、
[R-EXPLANATION-LINES](../spec/explanation-code.md#r-explanation-lines-行の確認と保存した行)、
[R-EXPLANATION-CODE-PANEL](../spec/explanation-code.md#r-explanation-code-panel-画面と遷移)（抜粋と `Open in Code` の項）、
[R-EXPLANATION-READING](../spec/explanation.md#r-explanation-reading-読む画面とコメントの入口)、
[R-EXPLANATION-VIEW](../spec/explanation.md#r-explanation-view-入口と移動)、
[R-VIEW](../spec/view.md#r-view-差分の表示)（会話の一覧の 1 行目の `Excerpt`）。
画面の合意書の「抜粋のブロック」。変更の合意書の Q1・Q4。
前提: ステップ 4、6。
変えてよい場所: `web/assets/`（`diagrams/` を除く）、`web/index.html`、`scripts/test-explanation-view.mjs`、`scripts/lib/`、`PROJECT.md`。

作るもの:

- 抜粋のブロック。任意の `title`、パスと行の範囲、保存した行（1 列の差分の行。行番号と、消えた行・足した行の色と記号）、
  `Open in Code`。14 行を超えたら最初の 8 行と最後の 4 行を残して畳み、`Show N more lines` でその場で全部を出す。
  見た目は `code` パーツと見分けられること（画面の合意書）。
- `Outdated` の印。画面が自分の一覧で参照を解決し、同じ範囲のいまの行と保存した行を比べる（ステップ 2 の判定）。
  見た目はコメントの outdated の表示にそろえる。一覧で解決できない・片側がない・範囲がいまの行数を超えるときは、
  `Outdated` に加えて `Reference unavailable for this display version` と理由を出し、`Open in Code` を使えない状態にする。
  行数が null であることは理由にしない（`resolveCodeReference` を直す）。
- `Open in Code`。その参照で Code の見方へ移る。移った先はいまのコード。行数が null のエントリでも内容を読んで範囲を確認し、
  超えていれば理由を示して移らない（ブロックの参照の移動も同じ。`features/explanation.js` の `followExplanationReference`）。
  読んでいる説明が無い返信からも使える。`Back to explanation` は EXPLANATION の見方から移ったときだけ（A7）。
- 抜粋へのコメント。入口は抜粋の見出しの行のコメントのボタン（図のコメントのボタンと同じ見た目）。対象はブロック全体。
  入力欄の引用は抜粋の `title`、なければパスと行の範囲。保存したコメントの札はブロックの直下。
  抜粋の行は選んで写せるが、選んでもコメントのボタンは出さない（`features/explanation/selection.js`）。
- 会話パネルの返信・発言の中の抜粋と、スレッドの引用の抜粋（コメントの元の説明版の保存した行）。同じ項目を同じ畳み方で出す。
- 会話の一覧の 1 行目の呼び名 `Excerpt`（`conversation-model.js`）。
- 面を開く・抜粋を出すだけでは、ファイルの Seen を付けない。

完了条件: 下のテストとブラウザ検査が通り、`npx tsc -p web --noEmit` と `node --test web` が通る。
示し方: test。

- `node --test web`: `an_excerpt_only_post_is_listed_as_Excerpt`、`fourteen_saved_lines_are_not_folded_and_twenty_fold_to_twelve_with_eight_hidden`、
  `a_null_line_count_does_not_make_a_reference_unavailable`（名前は既存のテストの書き方に合わせてよい）
- `node scripts/test-explanation-view.mjs <target/release/kemi>` に場面を足す（agent-browser が要る）:
  - 作業ツリーのレビュー。説明・返信・発言の抜粋が出る。指した範囲の前に行を足して取り込み直すと、行はそのままで `Outdated` が付く。
    元に戻して取り込み直すと消える。保留して復元しても同じ行が出る。
  - 版 1 の抜粋にコメント → コードを変えて版 2 → 本文の抜粋は版 2 の行、スレッドの引用の抜粋は版 1 の行。
  - 抜粋の `Open in Code` で Code の見方のその行へ移り、`Back to explanation` で元の読み位置へ戻る。
  - 20 行の抜粋が 12 行と `Show 8 more lines` を出し、押すと全部出る。
  - `--live` のレビューで、返信と発言の抜粋が出て、同じ手順で `Outdated` が付いて消える（変更の合意書の「確認していないこと」の 1 つ目）。

実装に任せること: モジュールの分け方と名前（層の規則と `layers.test.js` を守る）、CSS のクラス名、場面を足す節と引数。
止めて戻す条件: `--live` のレビューで、返信の抜粋がコードの一覧で解決できない作りになっているとき（`--live` の Code の一覧の持ち方が違う）。
見つけた違いを付けて戻す。

## ステップ 8 — 図の要素の印とコードの面

目的: 参照を持つ図の要素に印を付け、押すと説明の横の列にコードの面を開く。狭い画面では下からのシートで開く。
仕様: [R-EXPLANATION-CODE-PANEL](../spec/explanation-code.md#r-explanation-code-panel-画面と遷移)、
[R-EXPLANATION-ELEMENT](../spec/explanation-code.md#r-explanation-element-図の要素の参照)、
[R-CONTENT-DIAGRAM](../spec/content-parts.md#r-content-diagram-図の型と描画)、
[R-VIEW](../spec/view.md#r-view-差分の表示)（右の列）、[R-NARROW](../spec/narrow.md#r-narrow-狭い画面)。
画面の合意書の「説明の横のコードの面」「狭い画面のコードの面」「参照を持つ図の要素の印」。変更の合意書の Q5。
前提: ステップ 7。
変えてよい場所: `web/assets/`（`diagrams/` を除く）、`web/index.html`、`scripts/test-explanation-view.mjs`、`scripts/lib/`、`PROJECT.md`。

作るもの:

- 印。参照を持つ要素のラベルの後ろに `‹›`、2 個以上なら上付きの数（A5）。参照を持つ要素がある図の見出しの行に `‹› opens code`。
  参照のない要素には付けない。印がラベルに重ならず、図の枠で切れないこと。
- 押下。参照を持つ要素は押せて、Tab で移れて、Enter か Space で開ける。図の上のドラッグと矢印キーは、いまどおり図を動かす
  （ドラッグを押下と取り違えない）。別表示（拡大のダイアログ）の中の要素は、印は出すが押せない。
  grid の長いラベルは A6 のとおり。`sequence` の message は描いた順で対応を取る（設計上の制約）。
- コードの面。図の種類と図の見出し、押した要素のラベル（grid の長いラベルは全文）、同じ図の中での位置（例 `3 / 4`）、
  参照ごとのパスと行の範囲・保存した行・`Outdated`・`Open in Code`（ステップ 7 の部品を使う）。面の中の行は畳まない。
- `Prev` / `Next`。同じ図の、参照を持つ前後の要素へ。順は図の中で要素が書かれた順（`sequence` は events、`flow` は nodes、
  grid は `source` で node を定義した順）。端ではその向きを使えない状態にする。順と端の読みは純粋なモデルに置く。
- 閉じる。見出しの行の `×`（名前は `Close code`）か Esc。コメントの入力欄が開いていれば、Esc は入力欄を先に閉じる。
  閉じても読み位置は変わらず、右の列は開く前の Conversation の状態（開いていたか、畳んでいたか）に戻る。
- 右の列の交代。面と Conversation は同じ列を交代で使い、同時に出さない。端のタブ（`Code` と `Conversation`、文字だけ）で切り替え、
  `Code` のタブは面を開いている間だけ出す。切り替えてもスレッド、書きかけ、面に出していた要素を保つ。
- 幅。初期 420px。境界のドラッグと、境界にフォーカスして矢印・Home・End で変える（左のペインの境界 `features/side-pane.js` と同じ操作）。
  Conversation の幅とは別に覚える（A12。`storage.js`）。幅 720〜1000px でも、面は本文に重ねず横に並べる。
- 狭い画面（720px 未満）。面を下から出るシートで開く（高さは画面の半分）。会話パネルのシートとは同時に出さない。
  開く、`Prev` / `Next`、`Open in Code`、閉じる、を使える。狭い画面で変わる規則は、既存の 1 つのメディアクエリに集める。
- 面を開いても、いまの見方、読み位置、ファイルの Seen を変えない。

完了条件: 下のテストとブラウザ検査が通り、`npx tsc -p web --noEmit` と `node --test web`（`layers.test.js` を含む）が通る。
示し方: test。

- `node --test web`: `elements_with_references_are_ordered_as_written_for_each_diagram_kind`、
  `prev_is_unavailable_at_the_first_element_and_next_at_the_last`
- `node scripts/test-explanation-view.mjs <target/release/kemi>` に場面を足す。仕様の遷移の図の辺を 1 つずつ通す:
  - 3 種類の図のそれぞれで、参照を持つ要素をマウスで開く。Tab と Enter、Tab と Space でも開く。参照のない要素は押せず、印も無い。
  - `Prev` / `Next` で次の要素へ移る。最初の要素で `Prev`、最後の要素で `Next` が使えない。
  - Esc と `×` で閉じると、説明の読み位置が開く前と同じで、Conversation が開く前の状態に戻る。Seen の数が変わらない。
  - 面を開いている間に `Conversation` のタブで列が入れ替わり、`Code` のタブで同じ要素の面へ戻る。同時には出ない。
  - 境界のドラッグとキーで幅が変わり、読み込み直しても面の幅と Conversation の幅が別々に残る。
  - 面の `Open in Code` で Code の見方のその行へ移り、`Back to explanation` で元の読み位置へ戻る。
  - 要素から開いたコードが、行を足して取り込み直すと `Outdated` になり、戻すと消える。
  - 幅 390px で要素を押してシートが開き、`Prev` / `Next` と `Open in Code` が使え、閉じられる。
  - 別表示の中の要素は、印が出て、押しても面が開かない。

実装に任せること: feature とモジュールの分け方と名前、features の順番のどこに入れるか、印を SVG に足す方法
（描いた後に足すか、ラベルに含めて描かせるか）、押下を受け取る方法、タブとシートの DOM と CSS のクラス名。
止めて戻す条件: `web/assets/diagrams/` を書き換えないと、印か押下が作れないとき。どの条件が満たせないかを付けて戻す。

## ステップ 9 — 返信の中の図から開く面と、Code・Page の見方での列の交代

目的: 会話パネルの返信・発言の中の図の要素からも同じ面を開き、`Conversation` のタブで元のスレッドへ戻れるようにする。
仕様: [R-EXPLANATION-CODE-PANEL](../spec/explanation-code.md#r-explanation-code-panel-画面と遷移)（返信・発言の中の図の項と遷移の図）、
[R-EXPLANATION-ELEMENT](../spec/explanation-code.md#r-explanation-element-図の要素の参照)。変更の合意書の Q5。
前提: ステップ 8。
変えてよい場所: `web/assets/`（`diagrams/` を除く）、`web/index.html`、`scripts/test-explanation-view.mjs`、`scripts/lib/`。

作るもの:

- 返信・発言の中の図にも印を付け、要素を押すと右の列がコードの面に替わる。`Conversation` のタブで同じスレッドへ戻る
  （スレッド、書きかけを保つ）。
- Code の見方と、`--live` の Page の見方でも同じ動き。`--live` でないレビューが、`live` を含むパスのファイルを読み込まない約束を保つ。
- 返信の中の図から開いた面の `Open in Code`（A7）。

完了条件: 下のブラウザ検査が通る。
示し方: check。`node scripts/test-explanation-view.mjs <target/release/kemi>` に足した場面:

- 返信の中の図の、参照を持つ要素を押すと、右の列がコードの面に替わり、`Conversation` のタブで同じスレッドへ戻る
  （EXPLANATION の見方と Code の見方で）。
- `--live` のレビューの Page の見方で、同じ操作ができる。
- 既存の `node scripts/test-live.mjs <target/release/kemi>` と `node scripts/test-agent-channel.mjs <target/release/kemi>` が通る
  （`--live` でないレビューで読み込む URL の確かめを含む）。

実装に任せること: 面を開く操作の受け渡し（`actions.js` を通す）、場面を足す節。
止めて戻す条件: `--live` の Page の見方で、会話パネルの列がコードの面と交代できない作りになっているとき
（`--live` の骨組みが別の列を使っている、など）。見つけた作りを付けて戻す。

## ステップ 10 — 画面の証跡、計測、全体の確認

目的: 画面の合意書の証跡を置き、受け取りにかかる時間を測り、全体の検査を通す。
仕様: [画面の合意書](../../visual-check/explanation-code-links/agreement.md)、変更の合意書の「確認していないこと」の 3 つ目。
前提: ステップ 1〜9。
変えてよい場所: `visual-check/explanation-code-links/evidence/`、`visual-check/explanation-code-links/removal.md`、
見た目の違いを直すための `web/assets/`。

行うこと:

- ステップ 6 の検査を走らせ、合意書の 4 つの節の画面（1280・1000・390、light と dark）の画像と、見本との画素の違いを `evidence/` に置く。
  見本に無いもの（合意書の冒頭の 4 つ）は、既存の画面の見た目に合わせる。違いが合意の外かどうかは、比較のレビュー担当が決める。
  画面を直したら、画像を撮り直して検査を走らせ直す。
- 参照の多い説明の受け取りにかかる時間を測る。`scripts/gen-fixture.sh` で作ったコミットの範囲のフィクスチャに、
  別々のファイルを指す抜粋を数十個持つ説明を `kemi explain` で送り、かかった時間を報告する（条件と数字）。
  合否の数字は承認済みの文書に無いので、測った値を報告するだけ。
- 全体の検査を順に走らせる。

完了条件: `evidence/` に各画面の画像と違いがあり、下のコマンドがすべて通る。
示し方: check。この順で実行する。

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `cargo test`
4. `scripts/check-domain-purity.sh`
5. `npx tsc -p web --noEmit`
6. `node --test web`
7. `python3 -m unittest discover -s tests -p 'test_context_summary.py'`
8. `scripts/check-skill-format.sh`、`scripts/check-skill-frontmatter.sh`
9. `cargo build --release` の後、`node scripts/test-explanation-view.mjs target/release/kemi`、
   `node scripts/test-explanation-selection.mjs target/release/kemi`、`node scripts/test-agent-channel.mjs target/release/kemi`、
   `node scripts/test-narrow-screen.mjs target/release/kemi`、`node scripts/test-live.mjs target/release/kemi`

実装に任せること: 計測のフィクスチャの大きさ。
止めて戻す条件: agent-browser が使えず、ブラウザ検査と画像が作れないとき。作れなかった条件を、理由を付けて未確認として返す。

---

## 検証の対応

| 要件・節 | 示すステップ |
|---|---|
| Q1 抜粋の受理と拒否（R-EXPLANATION-EXCERPT） | 1（形）、3（3 つの入口） |
| Q1 抜粋の表示 | 7 |
| Q2 要素の参照（R-EXPLANATION-ELEMENT） | 1 |
| Q3 受け取り時の確認（R-EXPLANATION-LINES） | 2（範囲）、3（読み取りの数、終了コード） |
| Q4 保存した行、上限、JSON に入れないこと | 2、4 |
| Q4 `Outdated` の印、復元後の表示、引用の抜粋 | 7、8 |
| Q5 画面と遷移（R-EXPLANATION-CODE-PANEL） | 8、9 |
| Q6 契約の版（R-EXPLANATION-CODE-VERSION） | 4（セッション形式）、5（result・wait・context） |
| Q7 スキルと README | 5 |
| 画面の合意書の 4 つの節 | 6、10 |
| 会話の一覧の 1 行目（R-VIEW） | 7 |

## 実装に任せること（全体）

どれを選んでも承認済みの動きが変わらないもの。

- 型・関数・モジュール・CSS のクラスの名前と、ファイルの分け方（層の規則と `layers.test.js`、ドメインの純粋さを守る）。
- 保存した行のセッション内での持ち方と、画面がいまの行を読むための応答の形。
- 図の要素の押下を受け取る方法と、印を足す方法。
- 受け取り時に同じファイルを指す参照が複数あるときの読み取りのまとめ方。
- テストの名前の言い回し（この計画が挙げた名前は、見る振る舞いを示す。同じ振る舞いを見るなら言い回しは変えてよい）。

入力の形、上限、エラーの扱い、保存の形式は任せない。この計画と仕様に無い判断が要るときは、根拠の強い答えで進め、
覆す条件を付けて仮の答えとして報告する。

## 止める条件

- 承認済みの文書（変更の合意書、仕様、画面の合意書）どうし、または文書とコードが、計画では埋められない形で食い違うとき。
  どの文とどのコードかを付けて戻す。
- この計画のステップどうしが食い違うとき。
- 各ステップの「止めて戻す条件」。
- 承認済みの文書、`web/assets/diagrams/` を書き換えないと進めないとき。

## 範囲の外

変更の合意書の「このブランチで作らないもの」のとおり。

- 図を優先させる執筆の規則、執筆の指示のそのほかの直し。
- 時系列を示す図の型。
- `flow` の辺と grid の辺への参照。
- 図の要素を押したときに Code の見方へ直接切り替える動き。
- 右端のタブのアイコン。
- リリース（版の番号を上げてタグを打つこと）。
- 参照のない grid の node の、全文の開閉の見直し（A6）。
