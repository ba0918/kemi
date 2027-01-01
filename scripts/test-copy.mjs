// コピーの操作（R-SERVE）のブラウザ自動化。実際の kemi バイナリを起動し、写したものを貼り付けて確かめる。
//
//   node scripts/test-copy.mjs <kemi-bin>
//
// 1 回目の起動: 127.0.0.2 で開き、navigator.clipboard の無いページで、ファイルのパス、エージェントに渡すコマンド、
// コードのブロック、結果の JSON を写す。Chrome は 127.0.0.0/8 を secure context として扱い、平文 HTTP の
// 別ホストのページと同じ制限にならないので、navigator.clipboard は検査が外す。
// 2 回目の起動: 127.0.0.1 で開き、navigator.clipboard のあるページでファイルのパスを写す。
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';

import { browserSession, visible } from './lib/browser.mjs';
import { gitIn, temporaryDirectory } from './lib/fixture.mjs';
import { isolatedEnvironment, kemiOutput, launchKemi, stopKemi } from './lib/kemi.mjs';

if (!process.argv[2]) {
  console.error('usage: node scripts/test-copy.mjs <kemi-bin>');
  process.exit(2);
}
const binary = resolve(process.argv[2]);
const { browser, click, evaluate, waitFor, close } = browserSession(`kemi-copy-${process.pid}`, {
  describe: `JSON.stringify({
      path: document.querySelector('#file-header .path')?.textContent,
      focused: document.activeElement?.outerHTML.slice(0, 200),
      overlay: document.querySelector('#overlay-card')?.textContent.slice(0, 200),
    })`,
});

const PATH = 'docs/copied.txt';
const CODE = 'const value = 1;\n\n  indented();\n';
const COPY_PATH = '#file-header [data-focus-key="file-copy"]';
const COPY_CODE = '#cv-items .part-code-frame .part-copy';
const COPY_JSON = '#overlay-card .finish-row button';

/** セレクタの最初の要素を引く、ページの中の式。 */
const element = (selector) => `document.querySelector(${JSON.stringify(selector)})`;

/** 未追跡のファイルが 1 つだけの作業ツリー。開いたページはそのファイルを表示して始まる。 */
async function makeFixture() {
  const dir = await temporaryDirectory('kemi-copy-');
  const git = gitIn(dir);
  await git('init', '-q');
  await git('commit', '-q', '--allow-empty', '-m', 'base');
  await mkdir(join(dir, 'docs'));
  await writeFile(join(dir, PATH), 'one\ntwo\n');
  return dir;
}

async function openReview(url) {
  await browser('set', 'viewport', '1280', '800');
  await browser('open', url);
  await waitFor(`${element('#file-header .path')}?.textContent === ${JSON.stringify(PATH)} && document.querySelectorAll('[data-kemi-row]').length > 0`);
}

/** クリップボードの中身を、ページに置いた欄へ貼り付けて読む。 */
async function pasted() {
  await evaluate(`(() => {
    const field = document.createElement('textarea');
    field.id = 'kemi-pasted';
    field.style.cssText = 'position:fixed;top:0;left:0;z-index:99999';
    document.body.append(field);
    field.focus();
    return true;
  })()`);
  await browser('clipboard', 'paste');
  return evaluate(`(() => { const field = document.querySelector('#kemi-pasted'); const { value } = field; field.remove(); return value; })()`);
}

const fixture = await makeFixture();
const state = await temporaryDirectory('kemi-copy-state-');
const kemi = await launchKemi(binary, { cwd: fixture, state, args: ['--worktree', '--bind', '127.0.0.2'], review: true });
try {
  assert.ok(kemi.url.startsWith('http://127.0.0.2:'), kemi.url);
  await openReview(kemi.url);
  await evaluate(`Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true }); true`);

  // execCommand は人の操作の処理の中でだけ写せるので、ページの中の click() ではなく本物の入力で押す。
  await click(COPY_PATH);
  await waitFor(`${element(COPY_PATH)}.title === 'Copied'`);
  assert.equal(await evaluate(`document.activeElement === ${element(COPY_PATH)}`), true, 'copying keeps the focus on the button');
  assert.equal(await pasted(), PATH);
  console.log('PASS navigator.clipboard の無いページで、ファイルのパスを写せて、フォーカスはボタンに残る');

  await click('#rail-hand-info');
  await waitFor(visible('#rail-hand-note .hand-copy'));
  await click('#rail-hand-note .hand-copy');
  await waitFor(`${element('#rail-hand-note .hand-copy')}.textContent === 'Copied'`);
  assert.equal(await pasted(), `kemi wait ${kemi.id}`);
  await browser('press', 'Escape');
  console.log('PASS navigator.clipboard の無いページで、エージェントに渡すコマンドを写せる');

  await kemiOutput(binary, ['reply', kemi.id], {
    cwd: fixture,
    env: isolatedEnvironment(state),
    input: JSON.stringify({ writes: [{ type: 'message', parts: [{ type: 'code', body: CODE, language: 'js', role: 'example', title: 'Copied code' }] }] }),
  });
  await click('#btn-comments');
  await waitFor(visible(COPY_CODE));
  await click(COPY_CODE);
  await waitFor(`${element(COPY_CODE)}.getAttribute('aria-label') === 'Copied'`);
  assert.equal(await pasted(), CODE);
  console.log('PASS navigator.clipboard の無いページで、コードのブロックを改行と字下げのまま写せる');

  await click('#btn-finish');
  await click('#btn-approve');
  await waitFor(`!document.querySelector('#modal').hidden`);
  await click('#modal-ok');
  const { code, stdout } = await kemi.exited;
  assert.equal(code, 0);
  await waitFor(`${element(COPY_JSON)}?.textContent === 'Copy JSON'`);
  await click(COPY_JSON);
  await waitFor(`${element(COPY_JSON)}.textContent === 'Copied'`);
  assert.deepEqual(JSON.parse(await pasted()), JSON.parse(stdout));
  console.log('PASS navigator.clipboard の無いページで、結果の JSON を写せる');
} finally {
  await stopKemi(kemi, 'SIGTERM');
  await close();
}

const secureState = await temporaryDirectory('kemi-copy-state-');
const secure = await launchKemi(binary, { cwd: fixture, state: secureState, args: ['--worktree'] });
try {
  await openReview(secure.url);
  // 古い方式を使えなくしておき、navigator.clipboard で写したことを確かめる。
  await evaluate(`document.execCommand = () => false; true`);
  await click(COPY_PATH);
  await waitFor(`${element(COPY_PATH)}.title === 'Copied'`);
  assert.equal(await pasted(), PATH);
  console.log('PASS 127.0.0.1 で開いたページでは navigator.clipboard で写せる');
} finally {
  await stopKemi(secure, 'SIGTERM');
  await close();
}
