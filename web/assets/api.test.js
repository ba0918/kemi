import test from 'node:test';
import assert from 'node:assert/strict';
import { subscribeEvents } from './api.js';

/** 通知の流れの代わり。サーバの代わりに、テストが open・error・名前付きの通知を起こす。 */
class FakeEventSource {
  /** @type {FakeEventSource[]} */
  static opened = [];
  /** @param {string} url */
  constructor(url) {
    this.url = url;
    /** @type {Map<string, Set<(event: any) => void>>} */
    this.listeners = new Map();
    FakeEventSource.opened.push(this);
  }
  /**
   * @param {string} name
   * @param {(event: any) => void} handler
   * @param {{ once?: boolean }} [options]
   */
  addEventListener(name, handler, options) {
    const set = this.listeners.get(name) ?? new Set();
    const wrapped = options?.once ? (/** @type {any} */ event) => { set.delete(wrapped); handler(event); } : handler;
    set.add(wrapped);
    this.listeners.set(name, set);
  }
  /** @param {string} name */
  emit(name) {
    for (const handler of [...(this.listeners.get(name) ?? [])]) {
      handler({ data: '{}' });
    }
  }
}
Object.defineProperty(globalThis, 'EventSource', { configurable: true, value: FakeEventSource });

function subscribe() {
  const calls = { update: 0, unit: 0, missed: 0 };
  const noop = () => {};
  const ready = subscribeEvents(
    'screen 1/&',
    () => { calls.update += 1; },
    () => { calls.unit += 1; },
    { onThread: noop, onMessage: noop, onAgent: noop, onExplanation: noop, onMissed: () => { calls.missed += 1; } },
  );
  return { calls, ready, events: /** @type {FakeEventSource} */ (FakeEventSource.opened.at(-1)) };
}

test('the event stream carries the screen identity in its URL', () => {
  const { events } = subscribe();
  assert.equal(events.url, 'api/events?screen=screen+1%2F%26');
});

test('the first connection does not count as a missed update', async () => {
  const { calls, ready, events } = subscribe();
  events.emit('open');
  await ready;
  assert.deepEqual(calls, { update: 0, unit: 0, missed: 0 });
});

test('a reconnection notifies a possible update as a lagged stream does', () => {
  const { calls, events } = subscribe();
  events.emit('open');
  events.emit('error');
  events.emit('open');
  assert.deepEqual(calls, { update: 1, unit: 1, missed: 1 });
  events.emit('lagged');
  assert.deepEqual(calls, { update: 2, unit: 1, missed: 2 });
});

test('a connection made after the first one failed notifies a possible update', () => {
  const { calls, events } = subscribe();
  events.emit('error');
  events.emit('open');
  assert.deepEqual(calls, { update: 1, unit: 1, missed: 1 });
});
