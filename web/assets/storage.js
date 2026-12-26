// @ts-check
// localStorage の読み書きをここへ集める。下書きの鍵の計算は持たず、呼ぶ側が
// model.js の draftKey で作った鍵を渡す。
// localStorage が使えない（無効にした保存、容量切れ）ときは、覚えていない扱いにして書くのを諦める。
// 覚えるのは表示の好みと下書きだけなので、それを失ってもレビューは止めない（R-SERVE）。

/**
 * @param {string} key
 * @returns {string | null}
 */
function read(key) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/**
 * @param {string} key
 * @param {string} value
 */
function write(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // 覚えられなくても、ページの状態はそのまま使い続ける。
  }
}

/** @param {string} key */
function remove(key) {
  try {
    localStorage.removeItem(key);
  } catch {
    // 消せなくても、ページの状態はそのまま使い続ける。
  }
}

/**
 * @param {string} key
 * @returns {string}
 */
export function loadDraft(key) {
  return read(key) || "";
}

/**
 * 下書きは入力のたびに残す（CONTEXT.md の下書き）。
 * @param {string} key
 * @param {string} value
 */
export function saveDraft(key, value) {
  if (value === "") {
    remove(key);
  } else {
    write(key, value);
  }
}

/**
 * コメントとして送った下書きを消す。
 * @param {string} key
 */
export function clearDraft(key) {
  remove(key);
}

/** @returns {"unified" | "split"} */
export function loadMode() {
  return read("kemi-mode") === "split" ? "split" : "unified";
}

/** @param {"unified" | "split"} mode */
export function saveMode(mode) {
  write("kemi-mode", mode);
}

/** @returns {string} */
export function loadTheme() {
  return read("kemi-theme") || "auto";
}

/** @param {string} theme */
export function saveTheme(theme) {
  write("kemi-theme", theme);
}

/**
 * 広い画面で会話パネルを開いているか（表示の好み。R-SERVE）。既定は畳んだ帯。
 * @returns {boolean}
 */
export function loadConversationOpen() {
  return read("kemi-conversation-open") === "1";
}

/** @param {boolean} open */
export function saveConversationOpen(open) {
  write("kemi-conversation-open", open ? "1" : "0");
}

/**
 * 会話パネルの幅（px）。覚えていなければ null。
 * @returns {number | null}
 */
export function loadConversationWidth() {
  const width = Number(read("kemi-conversation-width"));
  return Number.isFinite(width) && width > 0 ? width : null;
}

/** @param {number} width */
export function saveConversationWidth(width) {
  write("kemi-conversation-width", String(Math.round(width)));
}

/**
 * コードの面の幅（px）。会話パネルの幅とは別に覚える。覚えていなければ null。
 * @returns {number | null}
 */
export function loadCodePanelWidth() {
  const width = Number(read("kemi-code-panel-width"));
  return Number.isFinite(width) && width > 0 ? width : null;
}

/** @param {number} width */
export function saveCodePanelWidth(width) {
  write("kemi-code-panel-width", String(Math.round(width)));
}

/**
 * 左のペイン（ファイルツリー、説明の目次、ページのツリー）の幅と、畳んでいるか。見方ごとに覚える
 * （表示の好み。R-SERVE）。幅を覚えていなければ null。
 * @param {string} view
 * @returns {{ width: number | null, collapsed: boolean }}
 */
export function loadSidePane(view) {
  const width = Number(read(`kemi-side-${view}-width`));
  return {
    width: Number.isFinite(width) && width > 0 ? width : null,
    collapsed: read(`kemi-side-${view}-collapsed`) === "1",
  };
}

/**
 * @param {string} view
 * @param {{ width: number, collapsed: boolean }} pane
 */
export function saveSidePane(view, pane) {
  write(`kemi-side-${view}-width`, String(Math.round(pane.width)));
  write(`kemi-side-${view}-collapsed`, pane.collapsed ? "1" : "0");
}
