// @ts-check
// レビューの取り込みと、ファイルの選択・見た・由来・ツリーの絞り込み。

import { invalidateHorizontalWidth } from "./horizontal-scroll.js";
import * as api from "../api.js";
import { actions } from "../actions.js";
import { copyText, dom } from "../dom.js";
import {
  currentEntry,
  currentUnit,
  fileCacheKey,
  flatten,
  isShowingFile,
  originKey,
  originShown,
  state,
} from "../state.js";
import {
  clearedFileView,
  filterAndSortFiles,
  nextHighlightOverride,
  treeOrder,
} from "../model.js";
import { withQuoteLines } from "../conversation-model.js";
import {
  acceptFileData,
  captureAnchor,
  fetchFileData,
  recomputeDisplay,
  renderDiff,
  renderFloating,
  resetHeights,
  scheduleRender,
} from "./display.js";
import { applyPendingJump, revealInTree } from "./navigation.js";
import { renderConversation } from "../views/conversation.js";
import { renderRendered } from "../views/rendered.js";
import { renderFileHeader, renderGroupHeader, renderNotice } from "../views/file-header.js";
import {
  renderHeader,
  renderProgress,
  renderUpdateBadge,
} from "../views/header.js";
import { showOverlay } from "../views/overlay.js";
import { markTreeItemSeen, renderTree, resetTreeItems, updateGroupHead } from "../views/tree.js";

/** @typedef {import("../model.js").FileEntry} FileEntry */
/** @typedef {import("../state.js").Entry} Entry */

/**
 * レビューの応答を表示に取り込む。コメントは両方の単位の分を持つので、取得し直した
 * 応答（fresh）のときだけ置き換える。
 * @param {any} review
 * @param {boolean} fresh
 */
export function applyReview(review, fresh) {
  const token = review.diff_display_version ?? null;
  if (state.codeToken !== token) state.reviews = new Map();
  state.codeToken = token;
  state.review = review;
  if (Array.isArray(review.units)) {
    state.units = review.units;
  }
  if (fresh) {
    state.allComments = withQuoteLines(review.comments || [], review.quote_lines);
    state.messages = review.messages || [];
    if (review.agent) {
      state.agent = review.agent;
    }
    actions.shownPartsReplaced();
  }
  const unit = currentUnit();
  if (unit) {
    state.reviews.set(unit, review);
  }
  state.entries = flatten(review);
  resetTreeItems();
  state.treeVersion += 1;
  rebuildVisible();
  actions.explanationCodeChanged();
}

/**
 * コメント・発言・エージェントの状態を置き換える（applyReview の fresh）ために、レビューを読む。読んでいる間に
 * 通知か書いた応答を取り込んでいたら、読んだものはそれより古いことがあり、置き換えると届いた返信や発言が消えるので、
 * 読み直す（agent.js の resyncAgent と同じ）。読み直しは refresh なしで読む（読み直しの走査は最初の 1 回で済んでいる）。
 * @param {boolean} refresh
 * @param {string | null} unit
 */
export async function readReview(refresh, unit) {
  const comments = state.allComments;
  const messages = state.messages;
  const agent = state.agent;
  const review = await api.getReview(refresh, unit);
  if (state.allComments !== comments || state.messages !== messages || state.agent !== agent) {
    return readReview(false, unit);
  }
  return review;
}

/**
 * @param {string} [keepId]
 */
function rebuildVisible(keepId) {
  const byId = new Map(state.entries.map((entry) => [entry.file.id, entry]));
  const files = filterAndSortFiles(
    [...byId.values()].map((entry) => entry.file),
    { focusOnly: state.focusOnly, sortBySize: state.sortBySize },
  );
  // n / p と j / k が次のファイルを選ぶ順は、ツリーに描かれる順（R-NAV）。
  state.visible = treeOrder(/** @type {Entry[]} */ (files.map((file) => byId.get(file.id))));
  state.treeVersion += 1;
  if (keepId !== undefined) {
    const found = state.visible.findIndex((entry) => entry.file.id === keepId);
    if (found >= 0) {
      state.index = found;
      state.current = state.visible[found];
    }
  }
  state.index = Math.max(0, Math.min(state.visible.length - 1, state.index));
}

export async function refresh() {
  if (state.submitted) {
    return;
  }
  state.updateAvailable = false;
  state.refreshing = true;
  renderUpdateBadge();
  const scrollTop = dom.viewport.scrollTop;
  // 取得中の展開応答が、新しいレビューで消えたキャッシュへ古い行を戻さないようにする。
  state.selectGeneration += 1;
  state.cache.clear();
  state.origins.clear();
  state.renderCache.clear();
  // 取得中の古い単位の応答が、新しいレビューの控えに入らないよう入れ物ごと替える。
  state.reviews = new Map();
  try {
    applyReview(await readReview(true, currentUnit()), true);
  } finally {
    state.refreshing = false;
    renderUpdateBadge();
  }
  // 取得待ちのスクロールで、古い内容の幅計測に消費されないよう到着後に破棄する。
  invalidateHorizontalWidth();
  const current = currentEntry();
  const keepId = current ? current.file.id : undefined;
  const keep =
    keepId === undefined
      ? undefined
      : state.entries.find((entry) => entry.file.id === keepId);
  rebuildVisible(keepId);
  renderHeader();
  renderTree();
  if (!keep && state.visible.length === 0) {
    showNoFile();
    actions.reloadThreadLines();
    return;
  }
  if (keep) {
    await selectEntry(keep, { scrollTop: false });
  } else {
    await selectIndex(state.index, { scrollTop: false });
  }
  dom.viewport.scrollTop = scrollTop;
  scheduleRender();
  // 表示中のファイルを読み終えてから。開いているスレッドが同じファイルなら読み直さずに済む。
  actions.reloadThreadLines();
}

/**
 * ファイルの表示（行、札、描画表示、取得中の印）を空にする。入力欄と選択は keepEditor のときだけ残す。
 * 描き直しは呼ぶ側。
 * @param {boolean} [keepEditor]
 */
function clearFileView(keepEditor = false) {
  Object.assign(
    state,
    clearedFileView(keepEditor ? { editor: state.editor, selection: state.selection } : null),
  );
  resetHeights();
}

/**
 * 表示できるファイルが無くなった（再取得や単位の切り替えで 0 件になった）。ファイル未選択に戻し、
 * 前のファイルの差分・札・描画した文書を消す。ツリーは呼ぶ側が描き直す。
 */
export function showNoFile() {
  state.current = null;
  // 取得中の前のファイルの応答で、空にした表示を上書きさせない。
  state.selectGeneration += 1;
  clearFileView();
  renderGroupHeader();
  renderFileHeader();
  renderNotice();
  renderFloating();
  renderDiff();
  renderRendered();
  renderConversation();
}

/**
 * @param {number} index
 * @param {{ scrollTop?: boolean }} [options]
 */
export async function selectIndex(index, options = { scrollTop: true }) {
  if (state.visible.length === 0) {
    renderGroupHeader();
    renderFileHeader();
    renderNotice();
    return;
  }
  state.index = Math.max(0, Math.min(state.visible.length - 1, index));
  await selectEntry(state.visible[state.index], options);
}

/**
 * @param {Entry} entry
 * @param {{ scrollTop?: boolean, keepEditor?: boolean }} [options]
 */
export async function selectEntry(entry, options = { scrollTop: true }) {
  if (state.submitted) {
    // 送信後はサーバが止まっていて、まだ読んでいないファイルは取れない。完了画面を残す。
    return;
  }
  // 狭い画面では、ファイルを選ぶと引き出しを閉じる（R-NARROW）。
  actions.closeDrawer();
  const sameFile = state.current !== null && state.current.file.id === entry.file.id;
  // テーマや構文ハイライトの切り替えは同じファイルを読み直すだけ。読んでいた位置を残す。
  const anchor = !options.scrollTop && sameFile ? captureAnchor() : null;
  state.current = entry;
  state.landing = null;
  const key = fileCacheKey(entry);
  state.cacheKey = key;
  const generation = ++state.selectGeneration;
  if (!sameFile) {
    // 前のファイルの描画した文書と札を、取得を待つ間も失敗した後も残さない。残すと、その文書の
    // `+` が新しいファイルと前の文書の行を組み合わせた入力欄を開く。
    clearFileView(options.keepEditor);
    renderRendered();
  }
  if (!state.cache.has(key)) {
    // ヘッダは取得を待たずに新しいファイルへ切り替え、取得中は操作できなくする。
    state.loading = true;
    state.rows = [];
    state.display = [];
    state.displayFileId = null;
    resetHeights();
    state.threads = { byLine: new Map(), floating: [] };
    renderTree();
    renderGroupHeader();
    renderFileHeader();
    renderNotice();
    renderFloating();
    renderDiff();
    /** @type {any} */
    let data;
    try {
      data = await fetchFileData(entry);
    } catch (error) {
      if (generation === state.selectGeneration) {
        // 読み込み中のまま止まらないよう戻す。選び直せば取り直す。
        state.loading = false;
        renderFileHeader();
        renderNotice();
        renderDiff();
        showOverlay("could not read the file", String(error));
      }
      return;
    }
    if (generation !== state.selectGeneration) {
      // 取得中に別のファイルが選ばれた。古い応答で表示を上書きしない。
      return;
    }
    acceptFileData(key, data);
  }
  state.loading = false;
  const data = state.cache.get(key);
  state.rows = data.rows || [];
  state.binary = Boolean(data.binary);
  state.renderInfo = data.render || null;
  state.highlightCapable = Boolean(data.highlight && data.highlight.capable);
  state.highlightEnabled = Boolean(data.highlight && data.highlight.enabled);
  if (!options.keepEditor) {
    state.selection = null;
    state.editor = null;
  }
  if (options.scrollTop) {
    dom.viewport.scrollTop = 0;
  }
  recomputeDisplay(anchor);
  renderTree();
  renderGroupHeader();
  renderFileHeader();
  renderNotice();
  renderFloating();
  renderDiff();
  // 会話パネルの「This file」の絞り込みと、開いたスレッドの対象の行は表示中のファイルで決まる。
  renderConversation();
  // 描画表示で見るファイルは、取得して出してから移り先へ送る（R-RENDER）。
  await actions.applyRenderedView(entry);
  if (generation !== state.selectGeneration) {
    return;
  }
  applyPendingJump();
  void loadOrigin(entry);
}

/**
 * 移り先のファイルを表示する。移り先の行の指定があれば、ツリーをそこまで開き、
 * 表示し終えた後にその行へ送る。
 * @param {Entry} entry
 * @param {{ side: string, line: number | null }} [target] 無ければ、送らずに表示だけする
 */
export async function jumpToEntry(entry, target) {
  if (target) {
    revealInTree(entry);
    state.pendingJump =
      target.line === null ? null : { side: target.side, line: target.line };
  }
  const visibleIndex = state.visible.findIndex(
    (candidate) => candidate.file.id === entry.file.id,
  );
  if (visibleIndex >= 0) {
    state.index = visibleIndex;
  }
  await selectEntry(entry, { scrollTop: true });
}

/**
 * @param {FileEntry} file
 */
export async function toggleSeen(file) {
  if (state.submitted || state.loading || !isShowingFile(file.id)) {
    return;
  }
  const next = !file.seen;
  file.seen = next;
  markTreeItemSeen(file.id, next);
  const entry = currentEntry();
  if (entry) {
    updateGroupHead(entry.group.id);
    renderGroupHeader();
  }
  renderProgress();
  renderFileHeader();
  try {
    await api.postState({ file_id: file.id, seen: next });
  } catch {
    // 表示は先に更新し、失敗は次回の取得で戻る
  }
}

/**
 * 由来は差分の表示を待たせず、後から取りに行って付ける（R-ORIGIN）。
 * @param {Entry} entry
 */
async function loadOrigin(entry) {
  const id = entry.file.id;
  const key = originKey(id);
  if (!originShown() || state.origins.has(key)) {
    return;
  }
  state.origins.set(key, "pending");
  try {
    const data = await api.getOrigin(id, state.originForced.has(id));
    /** @type {Map<number, any>} */
    const blocks = new Map();
    for (const block of data.blocks || []) {
      blocks.set(Number(block.row), block);
    }
    state.origins.set(key, { ...data, blocks });
  } catch (error) {
    state.origins.set(key, { failed: String(error), blocks: new Map() });
  }
  if (isShowingFile(id)) {
    renderDiff();
  }
}

/**
 * @param {string} path
 * @param {HTMLButtonElement} element
 */
export async function copyPath(path, element) {
  const failure = await copyText(path);
  if (failure !== null) {
    showOverlay("could not copy", failure);
    return;
  }
  element.classList.add("copied");
  element.title = "Copied";
  window.setTimeout(() => {
    element.classList.remove("copied");
    element.title = "Copy path";
  }, 1_500);
}

/**
 * ハイライトを、有効 → 無効 → 自動の順に切り替える。表示色の読み直しだけなので、
 * 読んでいた位置は残す。
 * @param {Entry} entry
 */
export function toggleHighlight(entry) {
  invalidateHorizontalWidth();
  const next = nextHighlightOverride(
    state.highlightEnabled,
    state.highlightCapable,
  );
  if (next === null) {
    state.highlightOverrides.delete(entry.file.id);
  } else {
    state.highlightOverrides.set(entry.file.id, next);
  }
  void selectEntry(entry, { scrollTop: false });
}

/**
 * 上限を超えるファイルで、由来を求めるかどうかを切り替える。
 * @param {Entry} entry
 */
export function toggleOrigin(entry) {
  if (state.originForced.has(entry.file.id)) {
    state.originForced.delete(entry.file.id);
  } else {
    state.originForced.add(entry.file.id);
  }
  recomputeDisplay();
  renderFileHeader();
  renderDiff();
  void loadOrigin(entry);
}

/** 重要が付いたファイルだけを出す（R-FOCUS: ツリーだけを絞り、本文の表示は変えない）。 */
export function toggleFocusOnly() {
  state.focusOnly = !state.focusOnly;
  rebuildAndRenderTree();
}

export function toggleSortBySize() {
  state.sortBySize = !state.sortBySize;
  rebuildAndRenderTree();
}

/** 表示中のファイルは変えない。 */
function rebuildAndRenderTree() {
  const current = currentEntry();
  rebuildVisible(current ? current.file.id : undefined);
  renderHeader();
  renderTree();
}
