// @ts-check
// 内部 API の薄いラッパ（D7 の形はサーバが決める）。

/**
 * 断られた応答の本文が持つ理由（`error`）。JSON でないか理由が無ければ `fallback`。
 * @param {Response} response
 * @param {string} fallback
 * @returns {Promise<string>}
 */
async function errorMessage(response, fallback) {
  try {
    const payload = await response.json();
    if (payload && typeof payload.error === "string") {
      return payload.error;
    }
  } catch {
    // JSON でないエラーは status のまま
  }
  return fallback;
}

/**
 * @param {string} path
 * @returns {Promise<any>}
 */
async function getJson(path) {
  const response = await fetch(path, { headers: { Accept: "application/json" } });
  if (!response.ok) {
    const message = await errorMessage(response, `${path}: HTTP ${response.status}`);
    // 断られた応答と、サーバや通信の失敗とを呼び手が分けられるよう、status も持たせる。
    throw Object.assign(new Error(message), { status: response.status });
  }
  return response.json();
}

/** 要求の本文が大きすぎてサーバが読まずに断ったときの status。 */
export const TOO_LARGE = 413;

/**
 * @param {string} path
 * @param {unknown} body
 * @returns {Promise<any>}
 */
async function postJson(path, body) {
  const response = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    const message = await errorMessage(response, `HTTP ${response.status}`);
    // 断られた理由で振る舞いを変える呼び手のために、status も持たせる。
    throw Object.assign(new Error(message), { status: response.status });
  }
  return response.json();
}

/**
 * @param {boolean} [refresh]
 * @param {string | null} [unit] コミット範囲のグループ単位（`file` / `commit`）。省略時は起動時の単位。
 */
export function getReview(refresh = false, unit = null) {
  const params = new URLSearchParams();
  if (refresh) {
    params.set("refresh", "1");
  }
  if (unit) {
    params.set("unit", unit);
  }
  const query = params.toString();
  return getJson(`api/review${query ? `?${query}` : ""}`);
}

/**
 * 作成に失敗したグループ単位を作り直す。
 * @param {string} unit
 */
export function retryUnit(unit) {
  return postJson("api/unit", { op: "retry", unit });
}

/**
 * 表示の引数（暗いテーマの配色と、ハイライトの上書き）を足す。
 * @param {URLSearchParams} params
 * @param {{dark?: boolean, highlight?: string}} options
 */
function setDisplayParams(params, options) {
  if (options.dark) {
    params.set("dark", "1");
  }
  if (options.highlight) {
    params.set("highlight", options.highlight);
  }
}

/**
 * @param {string} id
 * @param {{from?: number, to?: number}|null} [range]
 * @param {{dark?: boolean, highlight?: string}} [options]
 */
export function getFile(id, range, options = {}) {
  const params = new URLSearchParams();
  if (range && range.from !== undefined && range.to !== undefined) {
    params.set("from", String(range.from));
    params.set("to", String(range.to));
  }
  setDisplayParams(params, options);
  const query = params.toString();
  return getJson(`api/file/${encodeURIComponent(id)}${query ? `?${query}` : ""}`);
}

/**
 * 参照の範囲にかかる、いまの内容の差分の行（R-EXPLANATION-LINES）。保存した行と同じ 1 列の並び。
 * 読めない・片側が無い・範囲がいまの行数を超えるときは、その理由で断られる。
 * @param {string} id
 * @param {import('./content-types.js').LineReference} reference
 * @returns {Promise<{lines: import('./content-types.js').SavedLine[]}>}
 */
export function getLines(id, reference) {
  const params = new URLSearchParams({
    side: reference.side,
    start: String(reference.start_line),
    end: String(reference.end_line),
  });
  return getJson(`api/lines/${encodeURIComponent(id)}?${params}`);
}

/**
 * 描画表示の HTML とブロックの一覧（R-RENDER）。表示時に初めて計算される。
 * @param {string} id
 * @param {{dark?: boolean, highlight?: string}} [options]
 */
export function getRender(id, options = {}) {
  const params = new URLSearchParams();
  setDisplayParams(params, options);
  const query = params.toString();
  return getJson(`api/render/${encodeURIComponent(id)}${query ? `?${query}` : ""}`);
}

/**
 * 最終形のファイルの由来。`force` で上限を超えるファイルでも求める。
 * @param {string} id
 * @param {boolean} force
 */
export function getOrigin(id, force) {
  return getJson(`api/origin/${encodeURIComponent(id)}${force ? "?force=1" : ""}`);
}

/**
 * @param {{file_id: string, seen?: boolean, collapsed?: boolean}} body
 */
export function postState(body) {
  return postJson("api/state", body);
}

/**
 * @param {object} body
 */
export function postComment(body) {
  return postJson("api/comment", body);
}

/** @param {{type: 'text', body: string}} part @param {boolean} [dark] */
export function renderPart(part, dark = false) {
  return postJson(`api/parts${dark ? '?dark=1' : ''}`, part);
}

/**
 * 保存した行を表示のために色付けした、行ごとの HTML。色付けできなければ html は null。
 * @param {string} path @param {import('./content-types.js').SavedLine[]} lines @param {boolean} [dark]
 * @returns {Promise<{html: string[] | null}>}
 */
export function highlightSavedLines(path, lines, dark = false) {
  return postJson(`api/highlight${dark ? '?dark=1' : ''}`, { path, lines });
}

/** @param {number|null} [revision] */
export function getExplanation(revision = null) {
  return getJson(`api/explanation${revision === null ? '' : `?revision=${revision}`}`);
}
/** @param {string} screen @param {number} revision */
export function holdExplanation(screen, revision) {
  return postJson('api/explanation', { op: 'hold', screen, revision });
}
/** @param {string} screen @param {number} revision */
export function releaseExplanation(screen, revision) {
  return postJson('api/explanation', { op: 'release', screen, revision });
}

/** @param {string} url */
export function registerExplanationPage(url) {
  return postJson('api/explanation', { op: 'register_page', url });
}

/**
 * レビュー全体への発言を書く。
 * @param {string} body
 */
export function postMessage(body) {
  return postJson("api/message", { body });
}

/** 前に渡した後の変化を、まとめてエージェントに渡す（R-AGENT-HAND）。 */
export function hand() {
  return postJson("api/hand", {});
}

/**
 * @param {"approved" | "changes_requested"} verdict
 */
export function submit(verdict) {
  return postJson("api/submit", { verdict });
}

/**
 * @typedef {{
 *   onThread: (comment: any) => void,
 *   onMessage: (message: any) => void,
 *   onAgent: (agent: any) => void,
 *   onMissed: () => void,
 *   onExplanation: (notice: any) => void,
 * }} AgentHandlers
 */

/** subscribeEvents が開いた通知の流れ。後から読み込むページの見方が聞き足す。 */
/** @type {EventSource | null} */
let serverEvents = null;

/**
 * 開いている通知の流れに、名前の通知の受け手を足す（`--live` のページの見方が使う）。
 * @param {string} name
 * @param {() => void} handler
 */
export function onServerEvent(name, handler) {
  serverEvents?.addEventListener(name, handler);
}

/**
 * スナップショットを預ける（live.md の R-PAGE-SNAPSHOT）。
 * @param {{ page: string, width: number, kind: string, html: string, description: unknown }} snapshot
 */
export function takeSnapshot(snapshot) {
  return postJson("api/snapshot", snapshot);
}

/**
 * ページにモックを割り当てる。path が null なら外す（live-compare.md の R-PAGE-MOCK）。
 * @param {string} page
 * @param {string | null} path
 */
export function assignMock(page, path) {
  return postJson("api/mock", { page, path });
}

/**
 * モックの URL を読めるか（live-compare.md の R-PAGE-MOCK）。届かなかったときも読めないとする。
 * @param {string} url
 * @returns {Promise<boolean>}
 */
export function mockReadable(url) {
  return fetch(url, { cache: "no-store" }).then((response) => response.ok, () => false);
}

/**
 * モックに選べるファイル（live-compare.md の R-PAGE-MOCK）。検索に合うものを 200 件までと、検索に合う全体の数。
 * @param {string} query パスに含む文字（空ならすべて）
 * @returns {Promise<{ files: string[], total: number }>}
 */
export function listMockFiles(query) {
  return getJson(`api/mock-files?q=${encodeURIComponent(query)}`);
}

/** 割り当てたモック。 */
export function listMocks() {
  return getJson("api/mocks");
}

/** 預けたスナップショットの見出し（取った順）。 */
export function listSnapshots() {
  return getJson("api/snapshots");
}

/**
 * @param {string} id
 */
export function getSnapshot(id) {
  return getJson(`api/snapshot/${encodeURIComponent(id)}`);
}

/**
 * @param {string} screen この画面の識別子（説明の版の保持を要求するときと同じもの）。サーバはこの流れが
 *   開いている間、画面がつながっているとみなし、説明の更新に容量が要るときもこの画面の保持を守る。
 *   つなぎ直しも同じ URL を使う
 * @param {() => void} onUpdate 新側の供給元が変わった（更新バッジ）
 * @param {() => void} onUnit もう片方のグループ単位の作成の状態が変わった
 * @param {AgentHandlers} agent 返信・発言・エージェントの状態の通知と、届かなかった通知の取り直し
 * @returns {Promise<void>} 最初につながった（サーバが通知を送り始めた）とき、またはつながらなかったときに解決する
 */
export function subscribeEvents(screen, onUpdate, onUnit, agent) {
  const events = new EventSource(`api/events?${new URLSearchParams({ screen })}`);
  serverEvents = events;
  events.addEventListener("update", onUpdate);
  events.addEventListener("unit", onUnit);
  /**
   * @param {string} name
   * @param {(payload: any) => void} handler
   */
  const json = (name, handler) =>
    events.addEventListener(name, (event) => {
      handler(JSON.parse(/** @type {MessageEvent} */ (event).data));
    });
  json("thread", agent.onThread);
  json("message", agent.onMessage);
  json("agent", agent.onAgent);
  json('explanation', agent.onExplanation);
  // どの通知を取りこぼしたかは分からない。更新があったものとして扱い、往復の中身も取り直す。
  events.addEventListener("lagged", () => {
    onUpdate();
    agent.onMissed();
  });
  // 切れていた間に届かなかった単位の状態と、返信・発言・エージェントの状態は、つなぎ直した
  // ときだけ読み直す。切れていた間の更新の通知も届いていないので、lagged と同じく更新があったものとして
  // 扱う（更新バッジを出すだけで、読み直しは人の操作を待つ）。最初の接続ではどれもしない（起動は
  // つながってから中身を読むので、取りこぼしは無い。単位を読み直すとレビュー全体をもう一度取り、
  // 往復の中身を読み直すとコメントをすべて差し替える）。
  let connected = false;
  events.addEventListener("open", () => {
    if (connected) {
      onUpdate();
      onUnit();
      agent.onMissed();
    }
    connected = true;
  });
  // 最初の接続に失敗しても起動は中身を読む。後でつながったときは読み直す（失敗した後に
  // 起きたことは届いていない）。
  events.addEventListener("error", () => {
    connected = true;
  });
  // サーバは通知の購読を始めてから応答のヘッダを返すので、open の後に起きたことは届く。
  return new Promise((resolve) => {
    events.addEventListener("open", () => resolve(), { once: true });
    events.addEventListener("error", () => resolve(), { once: true });
  });
}
