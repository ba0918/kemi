import test from 'node:test';
import assert from 'node:assert/strict';
import { resolveTheme } from './model.js';

// 覚えていた値を、起動時の読み込みの前に置く。範囲の外の幅と、知らないテーマ。
const stored = new Map([
  ['kemi-theme', 'neon'],
  ['kemi-conversation-width', '5000'],
  ['kemi-code-panel-width', '100'],
]);
Object.defineProperty(globalThis, 'localStorage', {
  configurable: true,
  value: {
    getItem: (/** @type {string} */ key) => stored.get(key) ?? null,
    setItem: (/** @type {string} */ key, /** @type {string} */ value) => void stored.set(key, value),
    removeItem: (/** @type {string} */ key) => void stored.delete(key),
  },
});
const { state, CONVERSATION_MIN_WIDTH, CONVERSATION_MAX_WIDTH } = await import('./state.js');

test('an unknown remembered theme reads as Auto and follows the system colors', () => {
  assert.equal(state.theme, 'auto');
  assert.equal(resolveTheme(state.theme, true), 'dark');
});

test('remembered widths outside the range the edge allows are clamped to it', () => {
  assert.equal(state.conversation.width, CONVERSATION_MAX_WIDTH);
  assert.equal(state.codePanel.width, CONVERSATION_MIN_WIDTH);
});
