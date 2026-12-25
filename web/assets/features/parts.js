// @ts-check
import { highlightSavedLines, renderPart } from '../api.js';
import { markdownFailure, showMarkdown } from '../views/parts.js';
import { showSavedLineColors } from '../views/excerpt.js';
import { state } from '../state.js';

/** @type {WeakMap<HTMLElement, string>} */
const markdownBodies = new WeakMap();

/** 描いた Markdown を控えておく数の上限。 */
const RENDERED_LIMIT = 500;

/**
 * 明暗と本文ごとの、サーバが描いた Markdown。会話パネルは描き直すたびに並びを全部作り直すので、
 * 控えが無いと、状態の通知やファイルの選択のたびに見えている本文の数だけ描かせ直す。サーバは同じ
 * 入力に同じ HTML を返す。上限を超えたら、最後に使ったのが最も前のものから捨てる。上限は件数で
 * 数え、本文の長さは数えない。
 * @type {Map<string, Promise<any>>}
 */
const renderedMarkdown = new Map();

/** @param {string} body @param {boolean} dark */
function renderMarkdown(body, dark) {
  const key = `${dark ? 'dark' : 'light'}:${body}`;
  const known = renderedMarkdown.get(key);
  if (known) {
    renderedMarkdown.delete(key);
    renderedMarkdown.set(key, known);
    return known;
  }
  const result = renderPart({ type: 'text', body }, dark);
  renderedMarkdown.set(key, result);
  // 失敗は控えない。次に描くときに問い合わせ直す。
  result.catch(() => {
    if (renderedMarkdown.get(key) === result) renderedMarkdown.delete(key);
  });
  if (renderedMarkdown.size > RENDERED_LIMIT) {
    const leastRecent = renderedMarkdown.keys().next().value;
    if (leastRecent !== undefined) renderedMarkdown.delete(leastRecent);
  }
  return result;
}

/** @param {string} body */
async function themedMarkdown(body) {
  for (;;) {
    const dark = state.dark;
    const result = await renderMarkdown(body, dark);
    // 応答待ちの間に明暗が変わった場合、古い配色を画面へ戻さない。
    if (dark === state.dark) return result;
  }
}

/** @param {string} body @param {HTMLElement} host */
export async function renderPartMarkdown(body, host) {
  markdownBodies.set(host, body);
  try {
    const result = await themedMarkdown(body);
    showMarkdown(host, result.html);
  } catch (error) {
    markdownFailure(host, body, error);
  }
}

/** @typedef {import('../content-types.js').SavedLine} SavedLine */

/** @type {WeakMap<HTMLElement, {path: string, lines: SavedLine[]}>} */
const savedLineSources = new WeakMap();

/**
 * 明暗とパスと行ごとの、サーバが色付けした保存した行。抜粋は描き直すたびに作り直すので控える。
 * 上限と古いものの捨て方は Markdown の控えと同じ。
 * @type {Map<string, Promise<{html: string[] | null}>>}
 */
const coloredLines = new Map();

/**
 * 行の並びごとの控えの鍵。描き直すたびに行を全部並べ直さないよう、同じ配列には同じ鍵を返す。
 * @type {WeakMap<SavedLine[], Map<string, string>>}
 */
const coloredLineKeys = new WeakMap();

/** @param {string} path @param {SavedLine[]} lines @param {boolean} dark */
function colorLinesKey(path, lines, dark) {
  let keys = coloredLineKeys.get(lines);
  if (!keys) {
    keys = new Map();
    coloredLineKeys.set(lines, keys);
  }
  const short = JSON.stringify([dark, path]);
  let key = keys.get(short);
  if (key === undefined) {
    key = JSON.stringify([dark, path, lines]);
    keys.set(short, key);
  }
  return key;
}

/** @param {string} path @param {SavedLine[]} lines @param {boolean} dark */
function colorLines(path, lines, dark) {
  const key = colorLinesKey(path, lines, dark);
  const known = coloredLines.get(key);
  if (known) {
    coloredLines.delete(key);
    coloredLines.set(key, known);
    return known;
  }
  // 断られた頼み（本文の上限を超えた行など）は無地として控える。控えから捨てると、描き直すたびに
  // 同じ行を送り直し、毎回無地で終わる。通信の失敗やサーバの失敗は捨てて、次に描くときに頼み直す。
  /** @type {Promise<{html: string[] | null}>} */
  const result = highlightSavedLines(path, lines, dark).catch((error) => {
    const status = error?.status;
    if (typeof status === "number" && status >= 400 && status < 500) return { html: null };
    if (coloredLines.get(key) === result) coloredLines.delete(key);
    throw error;
  });
  coloredLines.set(key, result);
  if (coloredLines.size > RENDERED_LIMIT) {
    const leastRecent = coloredLines.keys().next().value;
    if (leastRecent !== undefined) coloredLines.delete(leastRecent);
  }
  return result;
}

/** @param {string} path @param {SavedLine[]} lines */
async function themedColors(path, lines) {
  for (;;) {
    const dark = state.dark;
    const result = await colorLines(path, lines, dark);
    if (dark === state.dark) return result;
  }
}

/**
 * 保存した行を、出すときに色付けする（保存した行は色付けせずに保存する）。色付けできないか、
 * 頼めなければ無地のまま。
 * @param {string} path @param {SavedLine[]} lines @param {HTMLElement} host
 */
export async function colorSavedLines(path, lines, host) {
  savedLineSources.set(host, { path, lines });
  try {
    const result = await themedColors(path, lines);
    showSavedLineColors(host, result.html);
  } catch {
    /* 色付けを頼めなければ、無地の行のまま読める。 */
  }
}

export function refreshPartHighlights() {
  for (const host of document.querySelectorAll('.saved-lines')) {
    const source = savedLineSources.get(/** @type {HTMLElement} */ (host));
    if (source) void colorSavedLines(source.path, source.lines, /** @type {HTMLElement} */ (host));
  }
  for (const rendered of document.querySelectorAll('.part-markdown')) {
    const host = rendered.parentElement;
    const body = host ? markdownBodies.get(host) : undefined;
    if (body === undefined || !rendered.querySelector('pre > code')) continue;
    void themedMarkdown(body).then(result => {
      if (!rendered.isConnected) return;
      const template = document.createElement('template');
      template.innerHTML = result.html;
      const codes = template.content.querySelectorAll('pre > code');
      // 本文全体を置き換えると、Explanation のコメント札・入力欄・見出しの印が消える。
      rendered.querySelectorAll('pre > code').forEach((code, index) => {
        if (codes[index]) code.innerHTML = codes[index].innerHTML;
      });
    }).catch(() => { /* 色の再取得に失敗しても、表示中のコードとコピー操作は残す。 */ });
  }
}
