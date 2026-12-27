import assert from 'node:assert/strict';
import { test } from 'node:test';

import { CDP_CONNECT_TIMEOUT, CDP_REQUEST_TIMEOUT, connectCdp } from './cdp.mjs';

/**
 * Chrome は検査の中で動かせないので、WebSocket の代わりに、送られた要求を覚え、開く・応答する・閉じるを
 * 外から起こせる偽物を使う。WebSocket と同じく addEventListener と on<type> の両方で知らせる。
 */
class FakeSocket extends EventTarget {
  readyState = 0;
  /** @type {any[]} */
  sent = [];

  /** @param {Event} event */
  dispatchEvent(event) {
    this[`on${event.type}`]?.(event);
    return super.dispatchEvent(event);
  }

  open() {
    this.readyState = 1;
    this.dispatchEvent(new Event('open'));
  }

  /** @param {string} data */
  send(data) {
    if (this.readyState !== 1) return;
    this.sent.push(JSON.parse(data));
  }

  /** @param {object} response */
  reply(response) {
    this.dispatchEvent(new MessageEvent('message', { data: JSON.stringify(response) }));
  }

  close() {
    if (this.readyState === 3) return;
    this.readyState = 3;
    this.dispatchEvent(new Event('close'));
  }
}

/** promise がいま決まっているか（待ち中の処理を流してから読む）。 */
async function settled(promise) {
  const state = promise.then(() => 'resolved', (error) => `rejected: ${error.message}`);
  await new Promise((done) => setImmediate(done));
  return Promise.race([state, Promise.resolve('pending')]);
}

/** @param {FakeSocket} socket */
async function connected(socket) {
  const connecting = connectCdp(/** @type {any} */ (socket));
  socket.open();
  return connecting;
}

test('応答の id に合う要求だけが応答の結果で決まる', async () => {
  const socket = new FakeSocket();
  const { send } = await connected(socket);
  const first = send('Target.getTargets');
  const second = send('Target.attachToTarget', { targetId: 't' });
  socket.reply({ id: socket.sent[1].id, result: { sessionId: 's' } });
  assert.deepEqual(await second, { sessionId: 's' });
  assert.equal(await settled(first), 'pending');
  socket.reply({ id: socket.sent[0].id, error: { message: 'no' } });
  await assert.rejects(first, /no/);
});

test('応答を返さずに接続が閉じると、待っている要求はすべて失敗になる', async () => {
  const socket = new FakeSocket();
  const { send } = await connected(socket);
  const first = send('Target.getTargets');
  const second = send('Target.attachToTarget', { targetId: 't' });
  socket.close();
  const [firstState, secondState] = await Promise.all([settled(first), settled(second)]);
  assert.match(firstState, /^rejected: /);
  assert.match(secondState, /^rejected: /);
});

test('接続が切れた後に送った要求はすぐ失敗になる', async () => {
  const socket = new FakeSocket();
  const { send } = await connected(socket);
  socket.dispatchEvent(new Event('error'));
  assert.match(await settled(send('Input.dispatchMouseEvent')), /^rejected: /);
});

test('応答が来ない要求は期限で失敗になる', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const socket = new FakeSocket();
  const { send } = await connected(socket);
  const request = send('Input.dispatchTouchEvent');
  t.mock.timers.tick(CDP_REQUEST_TIMEOUT - 1);
  assert.equal(await settled(request), 'pending');
  t.mock.timers.tick(1);
  assert.match(await settled(request), /Input\.dispatchTouchEvent/);
});

test('開かない接続は期限で失敗になり、閉じられる', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const socket = new FakeSocket();
  const connecting = connectCdp(/** @type {any} */ (socket));
  t.mock.timers.tick(CDP_CONNECT_TIMEOUT);
  assert.match(await settled(connecting), /^rejected: /);
  assert.equal(socket.readyState, 3);
});

test('開く前に閉じた接続は失敗になる', async () => {
  const socket = new FakeSocket();
  const connecting = connectCdp(/** @type {any} */ (socket));
  socket.close();
  assert.match(await settled(connecting), /^rejected: /);
});
