# 見本との比較

`agreement.md` で見た目まで合意した画面（`sample/*.png` の 7 枚）を、作った画面と機械で比べる。
違いを報告するだけで、合否は出さない。リポジトリのルートで動かす。

```
node visual-check/explanation-code-links/check/compare.mjs --baseline-only   # 見本の描き直しだけ
cargo build --release
node visual-check/explanation-code-links/check/compare.mjs target/release/kemi
```

書くもの（`evidence/`）:

- `<画面>-baseline.png`: 見本（`sample/layout.html`）をこの環境で描き直した画像。比べるときの基準。
- `<画面>-baseline-vs-sample-diff.png`: 基準と `sample/<画面>.png` の差。違いがあるときだけ。
- `<画面>-product.png`: 作った画面。見本と同じ内容（`content.mjs`）を作業ツリーのレビューに出して撮る。
- `<画面>-diff.png`: 基準と作った画面の差。違う画素を赤、同じ画素を薄い灰色で塗る。
- `report.md`: 画面ごとの違う画素の数。

見本の上の帯（「この帯はモック用」）は kemi に無い。作った画面は帯の高さを除いた大きさで撮り、
基準からも帯を除いて比べる。巻き取りの位置は、説明の中の同じブロックの上端が基準と同じ高さに来るよう合わせる。

道具は、リポジトリの画面の検査と同じ `agent-browser`（`scripts/lib/browser.mjs`）と、
PNG の読み書きと画素の比較（`scripts/lib/png.mjs`）。
