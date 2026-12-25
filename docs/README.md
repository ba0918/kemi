# docs

kemi の文書の入口。各ディレクトリの役割と、いま正しい文書の一覧。

| ディレクトリ | 役割 | いまの文書 |
|---|---|---|
| `spec/` | 仕様。kemi が何をしなければならないか。契約（CLI、JSON、性能条件）の正典 | [`spec/kemi.md`](spec/kemi.md)（本体の索引。本体は責務ごとのファイルに分かれ、一覧はこの索引にある）、[`spec/agent-channel.md`](spec/agent-channel.md)（エージェントとの往復）、[`spec/live.md`](spec/live.md)（動いているページのレビュー）、[`spec/live-compare.md`](spec/live-compare.md)（比べる相手） |
| `design/` | 見た目の参照。仕様が採用したモックと、その比較に使った改訂前の画面 | [`design/ui-mock-v2.html`](design/ui-mock-v2.html)（`R-VIEW`）、[`design/ui-mock-conversation.html`](design/ui-mock-conversation.html)（会話パネル）、[`design/ui-mock-live-v2.html`](design/ui-mock-live-v2.html)（`--live`。前の参照 `ui-mock-live.html` に代わる。前のファイルも残してある）、[`design/ui-mock-explanation-reading.html`](design/ui-mock-explanation-reading.html)（Explanation の読む画面とコメントの入口） |
| `changes/` | 作業中のブランチの変更の合意書。そのブランチで作るものと確認の仕方を持ち、収束したら削除する | [`changes/explanation-code-links.md`](changes/explanation-code-links.md) |
| `images/` | README に掲載する実画面のスクリーンショット。公開用のサンプルを実バイナリで表示して撮影 | [`images/code-review.png`](images/code-review.png)（差分とコメントへの返信）、[`images/live-review.png`](images/live-review.png)（ページの比較） |

用語の読みの正典はルートの [`CONTEXT.md`](../CONTEXT.md)、残課題はルートの
[`TODO.md`](../TODO.md)、版ごとの変更はルートの [`CHANGELOG.md`](../CHANGELOG.md) にある。

説明の承認済み契約は [`spec/explanation.md`](spec/explanation.md)、
[`spec/content-parts.md`](spec/content-parts.md)、
[`spec/explanation-contracts.md`](spec/explanation-contracts.md)、
[`spec/explanation-code.md`](spec/explanation-code.md)（図の要素からコードを開く参照と、実コードの抜粋）。
