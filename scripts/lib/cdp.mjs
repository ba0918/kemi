// ブラウザ検査の CDP の接続。agent-browser に無い操作（タッチ、ホイールの量）を、ページへ直接送る。
// ブラウザが落ちたり接続が切れたりしても検査が止まり続けないよう、接続と要求のどちらにも期限を付け、
// 接続が閉じたら待っている要求をすべて失敗にする。

import { withTimeout } from './wait.mjs';

/** 接続が開くまでの期限（ms）。 */
export const CDP_CONNECT_TIMEOUT = 10000;
/** 要求 1 つの応答の期限（ms）。検査が送るのは入力の合成だけで、どれもすぐ返る。 */
export const CDP_REQUEST_TIMEOUT = 15000;

/**
 * WebSocket が開くのを待ち、CDP の要求を送れるようにする。開く前に閉じるか期限を過ぎたら、閉じて失敗にする。
 * @param {WebSocket} socket
 * @returns {Promise<{ send: (method: string, params?: object, sessionId?: string) => Promise<any>, close: () => void }>}
 */
export async function connectCdp(socket) {
  /** @type {() => void} */
  let stopWaiting = () => {};
  const opened = new Promise((resolve, reject) => {
    const fail = () => reject(new Error('the CDP connection closed before it opened'));
    socket.addEventListener('open', resolve);
    socket.addEventListener('close', fail);
    socket.addEventListener('error', fail);
    stopWaiting = () => {
      socket.removeEventListener('open', resolve);
      socket.removeEventListener('close', fail);
      socket.removeEventListener('error', fail);
    };
  });
  try {
    await withTimeout(opened, CDP_CONNECT_TIMEOUT, () => `the CDP connection did not open within ${CDP_CONNECT_TIMEOUT} ms`);
  } catch (error) {
    socket.close();
    throw error;
  } finally {
    stopWaiting();
  }

  /** 応答を待っている要求（id → 決め方）。 */
  /** @type {Map<number, { resolve: (result: any) => void, reject: (error: Error) => void }>} */
  const pending = new Map();
  /** 接続が終わった理由。終わってから送る要求は、送らずにこれで失敗にする。 */
  /** @type {Error | null} */
  let ended = null;
  const receive = (/** @type {MessageEvent} */ event) => {
    const response = JSON.parse(event.data);
    const waiting = pending.get(response.id);
    if (!waiting) return;
    pending.delete(response.id);
    response.error ? waiting.reject(new Error(JSON.stringify(response.error))) : waiting.resolve(response.result);
  };
  /** @param {Error} reason */
  const end = (reason) => {
    if (ended) return;
    ended = reason;
    socket.removeEventListener('message', receive);
    socket.removeEventListener('close', closed);
    socket.removeEventListener('error', failed);
    for (const waiting of pending.values()) waiting.reject(reason);
    pending.clear();
  };
  const closed = () => end(new Error('the CDP connection closed'));
  const failed = () => end(new Error('the CDP connection failed'));
  socket.addEventListener('message', receive);
  socket.addEventListener('close', closed);
  socket.addEventListener('error', failed);

  let sequence = 0;
  /** @type {(method: string, params?: object, sessionId?: string) => Promise<any>} */
  const send = (method, params = {}, sessionId = undefined) => {
    if (ended) return Promise.reject(ended);
    const id = ++sequence;
    const response = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
    socket.send(JSON.stringify({ id, method, params, sessionId }));
    return withTimeout(response, CDP_REQUEST_TIMEOUT, () => `CDP ${method} got no response within ${CDP_REQUEST_TIMEOUT} ms`)
      .finally(() => pending.delete(id));
  };
  const close = () => {
    end(new Error('the CDP connection was closed'));
    socket.close();
  };
  return { send, close };
}
