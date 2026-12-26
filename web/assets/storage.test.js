import test from 'node:test';
import assert from 'node:assert/strict';
import * as storage from './storage.js';

/**
 * localStorage を差し替えて fn を走らせ、元に戻す。
 * @param {PropertyDescriptor} descriptor
 * @param {() => void} fn
 */
function withLocalStorage(descriptor, fn) {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, ...descriptor });
  try {
    fn();
  } finally {
    if (original) {
      Object.defineProperty(globalThis, 'localStorage', original);
    } else {
      delete (/** @type {any} */ (globalThis)).localStorage;
    }
  }
}

const fails = () => {
  throw new Error('storage is not available');
};
/** 読み書きのたびに投げる localStorage（容量切れ、拒否された保存）と、触れただけで投げるもの（無効にした保存）。 */
const broken = {
  'methods that throw': { value: { getItem: fails, setItem: fails, removeItem: fails } },
  'access that throws': { get: fails },
};

for (const [name, descriptor] of Object.entries(broken)) {
  test(`with ${name}, every read returns its default and every write does nothing`, () => {
    withLocalStorage(descriptor, () => {
      assert.equal(storage.loadDraft('k'), '');
      assert.equal(storage.loadMode(), 'unified');
      assert.equal(storage.loadTheme(), 'auto');
      assert.equal(storage.loadConversationOpen(), false);
      assert.equal(storage.loadConversationWidth(), null);
      assert.equal(storage.loadCodePanelWidth(), null);
      assert.deepEqual(storage.loadSidePane('code'), { width: null, collapsed: false });
      storage.saveDraft('k', 'body');
      storage.saveDraft('k', '');
      storage.clearDraft('k');
      storage.saveMode('split');
      storage.saveTheme('dark');
      storage.saveConversationOpen(true);
      storage.saveConversationWidth(500);
      storage.saveCodePanelWidth(500);
      storage.saveSidePane('code', { width: 300, collapsed: true });
    });
  });
}
