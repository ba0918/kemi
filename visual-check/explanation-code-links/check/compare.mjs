// 画面の合意書の、見た目まで合意した画面を見本と比べる検査。違いを報告するだけで、合否は出さない。
//
//   node visual-check/explanation-code-links/check/compare.mjs --baseline-only
//   node visual-check/explanation-code-links/check/compare.mjs target/release/kemi
//
// 1. 見本（sample/layout.html）をこの環境で描き直し、sample/ の画像と比べる（描き直しが基準になる）。
// 2. 作った画面（kemi）に見本と同じ内容を出し、同じ幅と色で撮る。
// 3. 基準と機械で比べ、画素の違いを evidence/ に書く。
//
// 見本の上の帯（「この帯はモック用」）は kemi の画面に無い。作った画面は帯の高さを除いた大きさで撮り、
// 基準からも帯を除いて比べる。

import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { browserSession } from '../../../scripts/lib/browser.mjs';
import { gitIn, temporaryDirectory } from '../../../scripts/lib/fixture.mjs';
import { getJson, isolatedEnvironment, kemiOutput, launchKemi, postJson, stopKemi } from '../../../scripts/lib/kemi.mjs';
import { comparePixels, decodePng } from '../../../scripts/lib/png.mjs';
import { explanation, laterEdits, sampleFiles, threads } from './content.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const agreement = resolve(here, '..');
const sampleDir = join(agreement, 'sample');
const evidence = join(agreement, 'evidence');
const HEIGHT = 800;

/**
 * 見た目まで合意した画面。anchor は位置を合わせる要素で、見本のセレクタと、作った画面の説明のブロックの id。
 * sampleY を持つ画面は、見本の画像でその要素の上端が来る高さ（帯を含む画像の座標）に、見本を巻き取る。
 * 持たない画面は、要素を押したときに見本が自分で巻き取った位置を使う。
 * beforeEdits を持つ画面は、コードを書き換えて取り込み直す前に撮る。取り込み直した後は、説明の上に
 * 「別の表示の版の説明」の帯が貼り付き、見本に無いその帯が図の見出しの行や抜粋を隠す。
 * belowStatus を持つ画面は、説明の上に貼り付く版の行（見本に無い）の下に、ブロックの上端を下げて撮る。
 * 図の見出しの行（‹› opens code）を隠さないため。
 */
const SCREENS = [
  { name: 'panel-1280', width: 1280, scheme: 'light', panel: true, anchor: ['#fig-seq', 's2-b2'], sampleY: 280 },
  { name: 'panel-1000', width: 1000, scheme: 'light', panel: true, anchor: ['#fig-seq', 's2-b2'], sampleY: 432 },
  { name: 'dark-1280', width: 1280, scheme: 'dark', panel: true, anchor: ['#fig-seq', 's2-b2'], sampleY: 280 },
  { name: 'panel-390', width: 390, scheme: 'light', panel: true, anchor: ['#fig-seq', 's2-b2'] },
  { name: 'mark-1280', width: 1280, scheme: 'light', panel: false, conversation: true, beforeEdits: true, belowStatus: true, anchor: ['#fig-seq', 's2-b2'], sampleY: 129 },
  { name: 'excerpt-1280', width: 1280, scheme: 'light', panel: false, conversation: true, beforeEdits: true, anchor: ['#s3-h0', 's3-b4'], sampleY: 132 },
  { name: 'outdated-1280', width: 1280, scheme: 'light', panel: true, anchor: ['#s3-h1', 's3-b3'], sampleY: 133 },
];

const baselineOnly = process.argv.includes('--baseline-only');
const binaryArgument = process.argv.slice(2).find((arg) => !arg.startsWith('--'));
if (!baselineOnly && binaryArgument === undefined) {
  console.error('usage: compare.mjs --baseline-only | compare.mjs <kemi-binary>');
  process.exit(2);
}

const { browser, evaluate, waitFor, close } = browserSession(`kemi-compare-${process.pid}`, { timeout: 15000 });
const frames = () => evaluate('new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 50))))');
/** 巻き取りの動き（smooth の scrollIntoView）が止まるまで待つ。selector の上端が 10 フレーム続けて同じになったら止まったとみなす。 */
const settle = (selector) => evaluate(`new Promise((done) => {
  let last = NaN, same = 0;
  const tick = () => {
    const top = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect().top;
    same = top === last ? same + 1 : 0; last = top;
    if (same >= 10) done(top); else requestAnimationFrame(tick);
  };
  tick();
})`);

/** 要素の上端が y に来るよう、要素を巻き取っている親を動かす式。 */
const scrollTo = (selector, y) => `(() => {
  const target = document.querySelector(${JSON.stringify(selector)});
  if (!target) return 'missing ' + ${JSON.stringify(selector)};
  let box = target.parentElement;
  while (box && !(box.scrollHeight > box.clientHeight && /(auto|scroll)/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
  if (!box) return 'no scroller';
  box.scrollTop += target.getBoundingClientRect().top - ${y};
  return Math.round(target.getBoundingClientRect().top);
})()`;
const topOf = (selector) => `Math.round(document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect().top ?? NaN)`;

async function screenshot(path) {
  await browser('screenshot', path);
  return decodePng(await readFile(path));
}

/** 画像の上から rows 行を除く。 */
function dropTop(image, rows) {
  const height = image.height - rows;
  const pixels = Buffer.alloc(image.width * height * 4);
  image.pixels.copy(pixels, 0, rows * image.width * 4);
  return { width: image.width, height, pixels };
}

const name = (file) => relative(agreement, file);
const report = [];
await mkdir(evidence, { recursive: true });

// ---- 1. 見本の描き直し ----
const sampleUrl = pathToFileURL(join(sampleDir, 'layout.html')).href;
for (const screen of SCREENS) {
  await browser('set', 'viewport', String(screen.width), String(HEIGHT));
  await browser('set', 'media', screen.scheme);
  await browser('open', sampleUrl);
  await waitFor('!!window.mock');
  await frames();
  if (screen.panel) {
    await evaluate(`document.querySelector('#two-ref').dispatchEvent(new MouseEvent('click', { bubbles: true }))`);
    await settle(screen.anchor[0]);
  }
  if (screen.sampleY !== undefined) {
    await evaluate(scrollTo(screen.anchor[0], screen.sampleY));
    await frames();
  }
  screen.band = await evaluate(`Math.round(document.querySelector('.mockbar').getBoundingClientRect().height)`);
  screen.anchorY = await evaluate(topOf(screen.anchor[0]));
  console.log(`${screen.name}: ${screen.anchor[0]} top ${screen.anchorY}, band ${screen.band}`);
  const path = join(evidence, `${screen.name}-baseline.png`);
  screen.baseline = await screenshot(path);
  const sample = decodePng(await readFile(join(sampleDir, `${screen.name}.png`)));
  const diffPath = join(evidence, `${screen.name}-baseline-vs-sample-diff.png`);
  const result = await comparePixels(sample, screen.baseline, diffPath);
  report.push({ screen: screen.name, stage: 'baseline vs sample', ...result, diff: result.different > 0 ? name(diffPath) : null });
}

// ---- 2. 作った画面 ----
if (!baselineOnly) {
  const binary = resolve(binaryArgument);
  const root = await temporaryDirectory('kemi-compare-');
  const repo = join(root, 'repo');
  await mkdir(join(repo, 'src', 'delivery'), { recursive: true });
  const git = gitIn(repo);
  await git('init', '-q');
  const files = await sampleFiles(join(sampleDir, 'layout.html'));
  for (const file of Object.values(files)) {
    await writeFile(join(repo, file.path), file.old);
  }
  await git('add', '.');
  await git('commit', '-qm', 'base');
  for (const file of Object.values(files)) {
    await writeFile(join(repo, file.path), file.new);
  }
  await writeFile(join(root, 'explanation.json'), JSON.stringify(explanation(files)));
  const kemi = await launchKemi(binary, { cwd: repo, state: root, args: ['--worktree', '--explanation', join(root, 'explanation.json')], review: true });
  try {
    for (const thread of threads) {
      const comment = await postJson(kemi.url, 'api/comment', {
        op: 'add_explanation', explanation_revision: 1, block_id: thread.block, body: thread.body,
        ...(thread.selection ? { selection: thread.selection } : {}),
      });
      if (thread.replies.length > 0) {
        const writes = thread.replies.map((body) => ({ type: 'reply', comment_id: comment.id, parts: [{ type: 'text', body }] }));
        await kemiOutput(binary, ['reply', kemi.id], { cwd: repo, env: isolatedEnvironment(root), input: JSON.stringify({ writes }) });
      }
    }
    const capture = async (screen) => {
      const height = HEIGHT - screen.band;
      await browser('set', 'viewport', String(screen.width), String(height));
      await browser('set', 'media', screen.scheme);
      await browser('open', kemi.url);
      const block = `[data-explanation-block="${screen.anchor[1]}"]`;
      await waitFor(`!!document.querySelector(${JSON.stringify(block)})`);
      await frames();
      // 見本は、コードの面を出していない画面で会話パネルを開いている。
      if (screen.conversation) {
        await evaluate(`document.querySelector('#cv-rail').click()`);
        await waitFor(`document.querySelector('#conversation .cv-panel').checkVisibility()`);
        await frames();
      }
      if (screen.panel) {
        // 図は描き終えてから要素を押せるようになる。キーボードで開き、面が出なければ止める。
        const element = `[data-explanation-block="s2-b2"] [data-element-id="enqueue"]`;
        await waitFor(`!!document.querySelector(${JSON.stringify(element)})`);
        await evaluate(`document.querySelector(${JSON.stringify(element)}).dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))`);
        await waitFor(`!document.querySelector('#code-panel').hidden`);
        await frames();
      }
      // 見本の図は全体を収めて描いている。作った画面でも図の全体を出してから撮る。
      await evaluate(`document.querySelector('[data-explanation-block="s2-b2"] button[aria-label="Show whole diagram"]')?.click()`);
      await frames();
      await evaluate(scrollTo(block, screen.anchorY - screen.band));
      await frames();
      if (screen.belowStatus) {
        const statusBottom = await evaluate(`Math.ceil(document.querySelector('#explanation-status').getBoundingClientRect().bottom)`);
        await evaluate(scrollTo(block, Math.max(screen.anchorY - screen.band, statusBottom + 8)));
        await frames();
      }
      const path = join(evidence, `${screen.name}-product.png`);
      const product = await screenshot(path);
      const diffPath = join(evidence, `${screen.name}-diff.png`);
      const result = await comparePixels(dropTop(screen.baseline, screen.band), product, diffPath);
      screen.result = { screen: screen.name, stage: 'product vs baseline', ...result, diff: result.different > 0 ? name(diffPath) : null };
    };
    for (const screen of SCREENS.filter((s) => s.beforeEdits)) await capture(screen);
    for (const edit of laterEdits) {
      const file = files[edit.file];
      await writeFile(join(repo, file.path), file.new.replace(edit.from, edit.to));
    }
    await getJson(kemi.url, 'api/review?refresh=1');
    for (const screen of SCREENS.filter((s) => !s.beforeEdits)) await capture(screen);
    for (const screen of SCREENS) report.push(screen.result);
  } finally {
    await stopKemi(kemi);
  }
}
await close();

const lines = [
  '# 見本との画素の違い',
  '',
  '`check/compare.mjs` が書く。基準は見本をこの環境で描き直した画像（`*-baseline.png`）。作った画面（`*-product.png`）は、',
  '見本の上の帯の高さを除いた大きさで撮り、基準からも帯を除いて比べる。差の画像は、違う画素を赤、同じ画素を薄い灰色で塗る。',
  '',
  '| 画面 | 比べたもの | 違う画素 | 割合 | 差の画像 |',
  '|---|---|---:|---:|---|',
  ...report.map((r) => `| ${r.screen} | ${r.stage} | ${r.different} / ${r.total} | ${(r.ratio * 100).toFixed(2)}% | ${r.diff ?? '（違いなし）'} |`),
  '',
];
await writeFile(join(evidence, 'report.md'), lines.join('\n'));
console.log(lines.join('\n'));
