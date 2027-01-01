import test from 'node:test';
import assert from 'node:assert/strict';

// Node には document もクリップボードも無いので、copyText が触る所だけをブラウザの代わりに置く。
// 選択とフォーカスと本物のクリップボードは scripts/test-copy.mjs が実ブラウザで確かめる。

/** クリップボードに入っている文字列。 */
let clipboard = '';
/** 古い方式を受け付けるか。 */
let commandAllowed = true;
/** ページに残っている要素。 @type {unknown[]} */
let attached = [];
/** @type {Set<(event: unknown) => void>} */
const copyListeners = new Set();

const fakeDocument = {
  activeElement: null,
  querySelector: () => null,
  createElement: () => {
    const element = { style: {}, textContent: '', remove: () => { attached = attached.filter((other) => other !== element); } };
    return element;
  },
  createRange: () => ({ selectNodeContents: () => {} }),
  addEventListener: (/** @type {string} */ type, /** @type {(event: unknown) => void} */ listener) => {
    assert.equal(type, 'copy');
    copyListeners.add(listener);
  },
  removeEventListener: (/** @type {string} */ _type, /** @type {(event: unknown) => void} */ listener) => copyListeners.delete(listener),
  execCommand: (/** @type {string} */ command) => {
    if (command !== 'copy' || !commandAllowed) {
      return false;
    }
    for (const listener of copyListeners) {
      listener({ clipboardData: { setData: (/** @type {string} */ _type, /** @type {string} */ text) => { clipboard = text; } }, preventDefault: () => {}, stopPropagation: () => {} });
    }
    return true;
  },
  body: { append: (/** @type {unknown} */ element) => attached.push(element) },
};
Object.defineProperty(globalThis, 'document', { configurable: true, value: fakeDocument });
Object.defineProperty(globalThis, 'HTMLElement', { configurable: true, value: class {} });
Object.defineProperty(globalThis, 'getSelection', { configurable: true, value: () => null });
const { copyText } = await import('./dom.js');

/**
 * `navigator.clipboard` を置き換え、クリップボードを空にする。
 * @param {{ writeText: (text: string) => Promise<void> } | undefined} value
 * @param {{ command: boolean }} options
 */
function prepare(value, { command }) {
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { clipboard: value } });
  clipboard = '';
  commandAllowed = command;
}

const working = { writeText: async (/** @type {string} */ text) => { clipboard = text; } };
const refusing = { writeText: async () => { throw new Error('write permission denied'); } };

test('a page with a working clipboard copies without the old command', async () => {
  prepare(working, { command: false });

  assert.equal(await copyText('src/a.rs'), null);
  assert.equal(clipboard, 'src/a.rs');
});

test('a page without navigator.clipboard copies the exact text by the old command', async () => {
  prepare(undefined, { command: true });
  const text = '  {"a": 1}\r\n\n\tend \n';

  assert.equal(await copyText(text), null);
  assert.equal(clipboard, text);
});

test('without navigator.clipboard the copy happens while the press is still being handled', () => {
  prepare(undefined, { command: true });

  void copyText('now');

  assert.equal(clipboard, 'now');
});

test('a refused clipboard write falls back to the old command', async () => {
  prepare(refusing, { command: true });

  assert.equal(await copyText('kemi wait 01K5'), null);
  assert.equal(clipboard, 'kemi wait 01K5');
});

test('when neither way copies, the reason is returned', async () => {
  prepare(refusing, { command: false });
  assert.match(String(await copyText('x')), /write permission denied/);

  prepare(undefined, { command: false });
  const reason = await copyText('x');
  assert.ok(reason);
  assert.doesNotMatch(reason, /undefined/);
});

test('the old command leaves nothing behind in the page', async () => {
  for (const command of [true, false]) {
    prepare(undefined, { command });
    await copyText('x');
    assert.deepEqual(attached, []);
    assert.equal(copyListeners.size, 0);
  }
});
