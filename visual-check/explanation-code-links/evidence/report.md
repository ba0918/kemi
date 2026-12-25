# 見本との画素の違い

`check/compare.mjs` が書く。基準は見本をこの環境で描き直した画像（`*-baseline.png`）。作った画面（`*-product.png`）は、
見本の上の帯の高さを除いた大きさで撮り、基準からも帯を除いて比べる。差の画像は、違う画素を赤、同じ画素を薄い灰色で塗る。

| 画面 | 比べたもの | 違う画素 | 割合 | 差の画像 |
|---|---|---:|---:|---|
| panel-1280 | baseline vs sample | 298 / 1024000 | 0.03% | evidence/panel-1280-baseline-vs-sample-diff.png |
| panel-1000 | baseline vs sample | 298 / 800000 | 0.04% | evidence/panel-1000-baseline-vs-sample-diff.png |
| dark-1280 | baseline vs sample | 712 / 1024000 | 0.07% | evidence/dark-1280-baseline-vs-sample-diff.png |
| panel-390 | baseline vs sample | 0 / 312000 | 0.00% | （違いなし） |
| mark-1280 | baseline vs sample | 0 / 1024000 | 0.00% | （違いなし） |
| excerpt-1280 | baseline vs sample | 0 / 1024000 | 0.00% | （違いなし） |
| outdated-1280 | baseline vs sample | 18940 / 1024000 | 1.85% | evidence/outdated-1280-baseline-vs-sample-diff.png |
| panel-1280 | product vs baseline | 622571 / 966400 | 64.42% | evidence/panel-1280-diff.png |
| panel-1000 | product vs baseline | 551145 / 755000 | 73.00% | evidence/panel-1000-diff.png |
| dark-1280 | product vs baseline | 341264 / 966400 | 35.31% | evidence/dark-1280-diff.png |
| panel-390 | product vs baseline | 202042 / 296010 | 68.26% | evidence/panel-390-diff.png |
| mark-1280 | product vs baseline | 465045 / 966400 | 48.12% | evidence/mark-1280-diff.png |
| excerpt-1280 | product vs baseline | 532225 / 966400 | 55.07% | evidence/excerpt-1280-diff.png |
| outdated-1280 | product vs baseline | 673080 / 966400 | 69.65% | evidence/outdated-1280-diff.png |
