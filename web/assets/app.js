// @ts-check
// kemi のページ。仮想スクロールで表示中の行だけを DOM に載せる。

import { onHorizontalScroll, onCodeWheel, onHorizontalKey } from "./features/horizontal-scroll.js";
import * as api from "./api.js";
import { bindActions } from "./actions.js";
import { colorSavedLines, renderPartMarkdown } from './features/parts.js';
import { checkSavedLines } from './features/code-lines.js';
import {
  closeCodePanel,
  followShownParts,
  followView,
  onCodePanelResizerKey,
  openElementCode,
  showCodeTab,
  setupCodePanelResizer,
  startCodePanelResize,
  stepElement,
} from "./features/code-panel.js";
import {
  collapseAll,
  expandAll,
  expandSkip,
  onResize,
  scheduleRender,
  startRulerDrag,
  setMode,
  setWrap,
  showCollapsed,
  toggleOriginReason,
} from "./features/display.js";
import { applyNarrow, closeDrawer, toggleComments, toggleDrawer } from "./features/narrow.js";
import { navigate } from "./features/navigation.js";
import { setupSidePane } from "./features/side-pane.js";
import {
  applyReview,
  copyPath,
  refresh,
  selectIndex,
  toggleFocusOnly,
  toggleHighlight,
  toggleOrigin,
  toggleSeen,
  toggleSortBySize,
} from "./features/files.js";
import {
  applyRenderedView,
  openBlockEditor,
  setRendered,
  toggleRendered,
} from "./features/rendered.js";
import { applyTheme, onSystemThemeChange, stepTheme } from "./features/theme.js";
import {
  addComment,
  clearTapSelection,
  closeEditor,
  confirmDeleteComment,
  editComment,
  endSelection,
  extendSelection,
  openEditorAt,
  openFileWideEditor,
  startSelection,
  tapLine,
} from "./features/comments.js";
import { onUnitEvent, switchUnit } from "./features/units.js";
import {
  chooseFilter,
  closeConversation,
  closeThread,
  editFromThread,
  editPageComment,
  goToComment,
  keepPageCommentDraft,
  keepReplyDraft,
  loadCommitGroups,
  markLoaded,
  onConversationScroll,
  openConversation,
  openThread,
  reloadThreadLines,
  savePageCommentBody,
  setThreadFolded,
  showNewest,
  startResize,
  submitMessage,
  submitOnModEnter,
  submitReply,
  toggleConversation,
} from "./features/conversation.js";
import { openConfirm } from "./features/submit.js";
import {
  endComposition,
  handToAgent,
  receiveAgent,
  receiveMessage,
  receiveMissed,
  receiveThread,
  setResolved,
  startComposition,
} from "./features/agent.js";
import { renderConversation } from "./views/conversation.js";
import { renderNotice } from "./views/file-header.js";
import { onTreeFocusIn, onTreeKey, renderTree } from "./views/tree.js";
import { renderHeader, renderUpdateBadge } from "./views/header.js";
import { closeModal, closeOverlay, keepFocusInModal, keyHelpBody, openNotice, runModalAction } from "./views/overlay.js";
import { dom } from "./dom.js";
import { codePanelShown, conversationShown, currentEntry, displayWrap, state } from "./state.js";
import { keyAction } from "./model.js";
import { startExplanation, selectView, syncReviewView, openLatestExplanation, receiveExplanation, explanationChanged, explanationCodeChanged, showExplanationComment, followExplanationReference, openExplanationEditor, closeExplanationEditor } from './features/explanation.js';

/**
 * @param {KeyboardEvent} event
 */
function handleKey(event) {
  if (state.submitted) {
    // 送信後は完了画面だけを出す。ファイルの移動や見たの切り替えはしない。
    return;
  }
  // メニュー内のキー操作で背後のファイルや入力欄を操作しない。Escape はブラウザが処理する。
  if (document.querySelector(".topbar :popover-open, #rail-hand-note:popover-open")) {
    return;
  }
  if (event.key === "Escape") {
    // 図の別表示（モーダルの dialog）が一番上にある間は、Esc は dialog が自分で閉じる。下にあるものは閉じない。
    if (document.querySelector("dialog:modal")) {
      return;
    }
    if (!dom.modal.hidden) {
      closeModal();
      return;
    }
    if (!dom.overlay.hidden && !dom.overlayCard.classList.contains("finish")) {
      closeOverlay();
      return;
    }
    // 狭い画面のシートは重ねた覆いなので閉じる。広い画面の会話パネルは列なので閉じない。
    if (state.narrow && conversationShown()) {
      closeConversation();
      return;
    }
    if (state.drawerOpen) {
      closeDrawer();
      return;
    }
    if (state.editor) {
      closeEditor();
      return;
    }
    // コメントの入力欄を先に閉じる。入力欄の中の Esc は入力欄が受けて、ここへは来ない。
    if (closeExplanationEditor()) {
      return;
    }
    if (codePanelShown()) {
      closeCodePanel();
      return;
    }
  }
  const target = /** @type {HTMLElement} */ (event.target);
  if (
    target.tagName === "INPUT" ||
    target.tagName === "TEXTAREA" ||
    target.isContentEditable
  ) {
    return;
  }
  // 一覧はどの見方でも開ける。`?` は Shift を伴うので、Shift は見ない。
  // ほかの重ねた画面（確認ダイアログ、知らせ、図の別表示）の上には重ねない。
  const covered = !dom.modal.hidden || !dom.overlay.hidden || document.querySelector("dialog[open]") !== null;
  if (event.key === "?" && !event.ctrlKey && !event.metaKey && !event.altKey && !covered) {
    event.preventDefault();
    openNotice("Keyboard shortcuts", keyHelpBody(state.view));
    return;
  }
  if (state.view !== 'code') return;
  if (event.ctrlKey || event.metaKey || event.altKey || !dom.modal.hidden) {
    return;
  }
  const action = keyAction(event.key, state.visible.length, state.index, displayWrap());
  if (action.type === "file") {
    void selectIndex(Number(action.index), { scrollTop: true });
  } else if (action.type === "mode") {
    setMode(action.mode === "split" ? "split" : "unified");
  } else if (action.type === "nav") {
    void navigate(action.direction === -1 ? -1 : 1);
  } else if (action.type === "seen") {
    const entry = currentEntry();
    if (entry) {
      void toggleSeen(entry.file);
    }
  } else if (action.type === "wrap") {
    setWrap(Boolean(action.value));
  } else if (action.type === "rendered") {
    const entry = currentEntry();
    if (entry) {
      toggleRendered(entry);
    }
  }
}

/**
 * `--live` のページの見方の処理。`--live` のレビューでだけ、ページの見方を読み込んだ後に入れ替える。
 * それまでは何もしない（更新バッジは読み直すだけ）。
 * @type {{
 *   setView: (view: 'code'|'page', page?: string) => void,
 *   beforeHand: () => Promise<void>,
 *   refreshFromBadge: () => Promise<void>,
 *   showPageComment: (comment: any) => void,
 *   pageCommentsChanged: () => void,
 * }}
 */
const live = {
  setView: () => {},
  // 渡す前にすること。
  beforeHand: async () => {},
  // 更新バッジを押したとき。`--live` のレビューでは、ページの見方の間ならコードの見方に切り替えてから読み直す。
  refreshFromBadge: () => refresh(),
  // ページへのコメントをページの見方で見せる・変わったコメントを描き直す。
  showPageComment: () => {},
  pageCommentsChanged: () => {},
};

async function boot() {
  // サーバはつながる前の通知を送り直さないので、先に通知につながってから中身を読む（読んだ後、
  // つながる前に起きたことを取りこぼさない）。読んだ中身を描き終えるまでに届いた通知は、
  // 描き終えてから届いた順に取り込む（先に取り込むと、読んだ中身で上書きされる）。
  /** @type {(() => void)[] | null} */
  let held = [];
  // 起動に失敗したページには通知を取り込まない（溜め続けもしない）。
  let failed = false;
  /**
   * @template {any[]} A
   * @param {(...args: A) => void} handler
   * @returns {(...args: A) => void}
   */
  const afterBoot = (handler) => (...args) => {
    if (failed) {
      return;
    }
    if (held) {
      held.push(() => handler(...args));
    } else {
      handler(...args);
    }
  };
  await api.subscribeEvents(
    state.explanation.screen,
    afterBoot(() => {
      state.updateAvailable = true;
      renderUpdateBadge();
    }),
    afterBoot(() => void onUnitEvent()),
    {
      onThread: afterBoot(receiveThread),
      onMessage: afterBoot(receiveMessage),
      onAgent: afterBoot(receiveAgent),
      onMissed: afterBoot(()=>{receiveMissed();void receiveExplanation(null);}),
      onExplanation: afterBoot(notice=>{void receiveExplanation(notice);receiveMissed();}),
    },
  );
  try {
    applyReview(await api.getReview(false), true);
    markLoaded();
    renderHeader();
    renderConversation({ toEnd: true });
    void loadCommitGroups();
    renderTree();
    if (state.visible.length > 0 && !state.review?.explanation) {
      await selectIndex(0, { scrollTop: true });
    } else {
      renderNotice();
    }
    // ページの見方は `--live` のレビューでだけ読み込む（R-VERIFY）。modulepreload にも載せない。
    if (state.review?.live) {
      const { startLive, setLiveView, captureBeforeHand, showPageComment, refreshPageComments, refreshFromBadge } = await import(
        "./features/live.js"
      );
      startLive(state.review.live);
      Object.assign(live, {
        setView: setLiveView,
        beforeHand: captureBeforeHand,
        refreshFromBadge,
        showPageComment,
        pageCommentsChanged: refreshPageComments,
      });
    }
    await startExplanation(state.review);
  } catch (error) {
    failed = true;
    held = null;
    throw error;
  }
  const tasks = held;
  held = null;
  for (const task of tasks) {
    task();
  }
}

// 幅を見るのはここだけ。CSS の狭い画面のメディアクエリと同じ文字列（R-NARROW）。
const narrowQuery = window.matchMedia("(max-width: 719.98px)");
state.narrow = narrowQuery.matches;
narrowQuery.addEventListener("change", (event) => applyNarrow(event.matches));
document.addEventListener("keydown", handleKey);
document.addEventListener("compositionstart", startComposition);
document.addEventListener("compositionend", endComposition);
dom.btnTree.addEventListener("click", toggleDrawer);
dom.viewSwitch.addEventListener('click',event=>{
  const view=/** @type {HTMLElement} */(event.target).closest('button')?.dataset.reviewView;
  if(view==='code'||view==='page'||view==='explanation') void selectView(view,true);
});
dom.explanationUpdate.addEventListener('click',()=>void openLatestExplanation());
dom.drawerScrim.addEventListener("click", closeDrawer);
dom.menuWrap.addEventListener("click", () => setWrap(!displayWrap()));
dom.menuFocus.addEventListener("click", toggleFocusOnly);
dom.menuSort.addEventListener("click", toggleSortBySize);
dom.menuTheme.addEventListener("click", stepTheme);
dom.menuComments.addEventListener("click", toggleComments);
document.addEventListener("mouseup", endSelection);
dom.viewport.addEventListener("click", clearTapSelection);
dom.btnUnified.addEventListener("click", () => setMode("unified"));
dom.btnSplit.addEventListener("click", () => setMode("split"));
dom.btnWrap.addEventListener("click", () => setWrap(!displayWrap()));
dom.chipFocus.addEventListener("click", toggleFocusOnly);
dom.chipSort.addEventListener("click", toggleSortBySize);
dom.btnTheme.addEventListener("click", stepTheme);
dom.menuDetails.addEventListener("click", () => {
  dom.viewMenu.hidePopover();
  dom.btnMore.focus();
  dom.titleSheet.showPopover();
});
dom.updateBadge.addEventListener("click", () => void live.refreshFromBadge());
dom.btnHand.addEventListener("click", () => void handToAgent());
dom.railHand.addEventListener("click", () => void handToAgent());
dom.btnComments.addEventListener("click", toggleConversation);
dom.cvRail.addEventListener("click", openConversation);
dom.cvClose.addEventListener("click", closeConversation);
dom.cvResizer.addEventListener("pointerdown", startResize);
dom.railCode.addEventListener("click", showCodeTab);
dom.cpClose.addEventListener("click", closeCodePanel);
dom.cpPrev.addEventListener("click", () => stepElement(-1));
dom.cpNext.addEventListener("click", () => stepElement(1));
dom.cpResizer.addEventListener("pointerdown", startCodePanelResize);
setupCodePanelResizer();
dom.cpResizer.addEventListener("keydown", onCodePanelResizerKey);
setupSidePane();
dom.cvFilter.addEventListener("click", chooseFilter);
dom.cvCompose.addEventListener("submit", submitMessage);
dom.cvMessage.addEventListener("keydown", submitOnModEnter);
dom.cvReply.addEventListener("submit", submitReply);
dom.cvReplyText.addEventListener("keydown", submitOnModEnter);
dom.cvReplyText.addEventListener("input", keepReplyDraft);
dom.cvNewer.addEventListener("click", showNewest);
dom.cvItems.addEventListener("scroll", onConversationScroll);
dom.cvThreadBody.addEventListener("scroll", onConversationScroll);
for (const [button, verdict] of /** @type {const} */ ([
  [dom.submitApproved, "approved"],
  [dom.submitChanges, "changes_requested"],
])) {
  button.addEventListener("click", () => {
    dom.finishMenu.hidePopover();
    dom.btnFinish.focus();
    openConfirm(verdict);
  });
}
dom.modalCancel.addEventListener("click", closeModal);
dom.modalOk.addEventListener("click", runModalAction);
dom.modal.addEventListener("keydown", keepFocusInModal);
dom.modalClose.addEventListener("click", closeModal);
// 暗くした背景（箱の外）を押しても閉じる（R-VIEW）。
dom.modal.addEventListener("click", (event) => {
  if (event.target === dom.modal) {
    closeModal();
  }
});
dom.overlay.addEventListener("click", (event) => {
  if (event.target === dom.overlay) {
    closeOverlay();
  }
});
dom.tree.addEventListener("keydown", onTreeKey);
dom.tree.addEventListener("focusin", onTreeFocusIn);
dom.navPrev.addEventListener("click", () => void navigate(-1));
dom.navNext.addEventListener("click", () => void navigate(1));
dom.ruler.addEventListener("pointerdown", startRulerDrag);
dom.viewport.addEventListener("scroll", scheduleRender);
dom.viewport.addEventListener("wheel", onCodeWheel, { passive: false });
dom.horizontal.addEventListener("scroll", onHorizontalScroll);
dom.horizontal.addEventListener("keydown", onHorizontalKey);
window.addEventListener("resize", onResize);
window
  .matchMedia("(prefers-color-scheme: dark)")
  .addEventListener("change", onSystemThemeChange);

bindActions({
  selectView: view=>void selectView(view),
  syncReviewView,
  explanationChanged,
  explanationCodeChanged,
  showExplanationComment: comment=>void showExplanationComment(comment),
  followExplanationReference: (reference,pressed)=>void followExplanationReference(reference,pressed),
  openExplanationEditor,
  liveView: (view, page) => live.setView(view, page),
  renderPartMarkdown,
  colorSavedLines,
  checkSavedLines,
  openElementCode,
  viewShown: followView,
  shownPartsReplaced: followShownParts,
  addComment,
  closeThread,
  loadCommitGroups: () => void loadCommitGroups(),
  reloadThreadLines,
  editFromThread: (comment, unit) => void editFromThread(comment, unit),
  openThread,
  setThreadFolded,
  setResolved: (comment, resolved) => void setResolved(comment, resolved),
  applyRenderedView,
  beforeHand: () => live.beforeHand(),
  closeDrawer,
  closeEditor,
  collapseAll,
  confirmDeleteComment,
  copyPath,
  editComment,
  expandAll,
  expandSkip,
  extendSelection,
  goToComment,
  openEditorAt,
  openBlockEditor,
  openFileWideEditor,
  selectIndex,
  setRendered,
  showCollapsed,
  startSelection,
  switchUnit,
  tapLine,
  toggleHighlight,
  toggleOrigin,
  toggleOriginReason,
  toggleSeen,
  showPageComment: (comment) => live.showPageComment(comment),
  pageCommentsChanged: () => live.pageCommentsChanged(),
  editPageComment,
  keepPageCommentDraft,
  savePageCommentBody: (comment, body) => void savePageCommentBody(comment, body),
});

applyTheme();
boot().catch((error) => {
  dom.notice.hidden = false;
  dom.notice.textContent = `could not load: ${error}`;
});
