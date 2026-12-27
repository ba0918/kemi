// ブラウザ検査の agent-browser の呼び出しと、ページの中で読む式。

import assert from 'node:assert/strict';
import { execFile, spawnSync } from 'node:child_process';
import { promisify } from 'node:util';

import { onExit } from './exit.mjs';

const run = promisify(execFile);

/**
 * agent-browser に渡す環境変数。agent-browser 0.45.1 は click・fill・press などの後、各 iframe の中でスクロールが
 * 止まるのを待つ（上限 3 秒）。その待ちはタイマーで進むので、隠れた別オリジンの枠（`--live` のモックの枠など）では
 * Chrome がタイマーを約 1 秒単位にスロットリングし、操作のたびに約 2 秒待つ。スロットリングを止めてこの待ちをなくす。
 * スクリプトを止めた隠れた枠（`sandbox=""` のスナップショットの枠）での約 3.5 秒の待ちは、この設定では消えない
 * （click と fill は下の `click`・`fill` で避ける）。
 * 呼び出し側が AGENT_BROWSER_ARGS を決めていれば、その後ろに足す（agent-browser は改行で区切った引数を受け付ける）。
 * KEMI_BROWSER_THROTTLE_TIMERS=1 のときは足さず、Chrome の通常のタイマーで走らせる。
 */
const timerArgs = process.env.KEMI_BROWSER_THROTTLE_TIMERS === '1' ? [] : ['--disable-background-timer-throttling'];
const callerArgs = process.env.AGENT_BROWSER_ARGS ? [process.env.AGENT_BROWSER_ARGS] : [];
const browserArgs = [...callerArgs, ...timerArgs].join('\n');
const environment = browserArgs === '' ? process.env : { ...process.env, AGENT_BROWSER_ARGS: browserArgs };

/** 使ってから閉じていないセッション。検査がどこで落ちても、プロセスが終わるときに閉じる（ブラウザも止まる）。 */
const opened = new Set();
onExit('browser', () => {
  for (const session of opened) {
    spawnSync('agent-browser', ['--session', session, 'close'], { stdio: 'ignore', timeout: 15000 });
  }
});

/**
 * agent-browser のセッション 1 つの呼び出し。
 * @param {string} session
 * @param {{ timeout?: number, describe?: string }} [options] timeout は待ちの既定の期限（ms。省くと agent-browser の
 *   既定）。describe は待ちが尽きたときに添える、ページの状態を文字列で返す式。
 */
export function browserSession(session, { timeout, describe } = {}) {
  /** agent-browser を 1 回呼び、data を返す。失敗したら、agent-browser の出力を添える。 */
  const browser = async (...args) => {
    opened.add(session);
    const { stdout } = await run('agent-browser', ['--session', session, '--json', ...args], { maxBuffer: 16 * 1024 * 1024, env: environment })
      .catch((error) => { throw new Error(`agent-browser ${args.join(' ')}: ${error.stdout ?? ''}`, { cause: error }); });
    const result = JSON.parse(stdout);
    assert.equal(result.success, true, JSON.stringify(result));
    return result.data;
  };
  /*
   * click・fill の代わりに `find first <selector> click|fill` を使う。agent-browser 0.45.1 の click・fill は、押した後に
   * ページのすべての枠でスクロールが止まるのを待つ。`--live` のレビュー画面の、スクリプトを止めた隠れた枠
   * （`sandbox=""` のスナップショットの枠）はその待ちを進めないので、1 回の操作が期限の約 3.5 秒かかる。
   * `find first` は同じ本物の入力（見える位置へのスクロール、見えない・無効・覆われた要素なら失敗、最初に当たった要素）
   * をして、この待ちをせずに返る（計測で 3558 ms が 149 ms）。待たないのは `find` の内部の操作が待つ操作の一覧に
   * 無いためで、文書にある約束ではない。後の版でこの待ちが戻るか `find first` が無くなったら、ここを
   * `browser('click', selector)`・`browser('fill', selector, text)` に戻す。遅くなるだけで、検査はそのまま通る。
   * `find` は押している間だけ要素に data-agent-browser-located を付け、返る前に外す。
   * 受け取るのは CSS のセレクタだけ。スナップショットの参照（@e1）や role・text での指定は browser に直接渡す。
   */
  /** @param {string} selector */
  const click = (selector) => browser('find', 'first', selector, 'click');
  /** @param {string} selector @param {string} text */
  const fill = (selector, text) => browser('find', 'first', selector, 'fill', text);
  /** ページの中で式を評価する（引用符の扱いに困らないよう base64 で渡す）。 */
  const evaluate = async (code) => (await browser('eval', '-b', Buffer.from(code).toString('base64'))).result;
  /** 式が真になるのを待つ。 */
  const waitFor = async (code, waitTimeout = timeout) => {
    try {
      await browser('wait', ...(waitTimeout === undefined ? [] : ['--timeout', String(waitTimeout)]), '--fn', code);
    } catch (error) {
      if (describe === undefined) {
        throw error;
      }
      const snapshot = await evaluate(describe).catch(() => 'no snapshot');
      throw new Error(`wait failed for: ${code}\npage: ${snapshot}`, { cause: error });
    }
  };
  /** セッションを閉じる（ブラウザも止まる）。閉じられなくても検査は落とさない。 */
  const close = async () => {
    await run('agent-browser', ['--session', session, 'close']).catch(() => {});
    opened.delete(session);
  };
  return { browser, click, fill, evaluate, waitFor, close };
}

/**
 * 要素の式（null や undefined になりうる）が見えているかを読む式。箱があり（display: none の祖先の中に無い）、
 * visibility が hidden でない（hidden を継いだものも見えない）。
 * @param {string} element
 */
export const isVisible = (element) => `(() => { const e = ${element}; return e != null && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden'; })()`;

/**
 * セレクタの最初の要素が見えているかを読む式（isVisible）。
 * @param {string} selector
 */
export const visible = (selector) => isVisible(`document.querySelector(${JSON.stringify(selector)})`);

/**
 * CDP でページ（http://127.0.0.1: の最初のもの）につなぐ。agent-browser に無い操作（タッチ、ホイールの量）に使う。
 * @param {(...args: string[]) => Promise<any>} browser
 * @returns {Promise<{ cdp: (method: string, params?: object) => Promise<any>, close: () => void }>} cdp はつないだページに送る
 */
export async function attachToPage(browser) {
  const { cdpUrl } = await browser('get', 'cdp-url');
  const socket = new WebSocket(cdpUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  let sequence = 0;
  const send = (method, params = {}, sessionId = undefined) => new Promise((resolve, reject) => {
    const id = ++sequence;
    const receive = (event) => {
      const response = JSON.parse(event.data);
      if (response.id !== id) return;
      socket.removeEventListener('message', receive);
      response.error ? reject(new Error(JSON.stringify(response.error))) : resolve(response.result);
    };
    socket.addEventListener('message', receive);
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  try {
    const target = (await send('Target.getTargets')).targetInfos.find((t) => t.type === 'page' && t.url.startsWith('http://127.0.0.1:'));
    const { sessionId } = await send('Target.attachToTarget', { targetId: target.targetId, flatten: true });
    return { cdp: (method, params = {}) => send(method, params, sessionId), close: () => socket.close() };
  } catch (error) {
    socket.close();
    throw error;
  }
}
