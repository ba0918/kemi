// @ts-check
import * as api from "../api.js";
import { actions } from "../actions.js";
import { dom } from "../dom.js";
import { state, fileCacheKey, explanationInteractable } from "../state.js";
import { resolveCodeReference, explanationElementId, notificationAfterOpening } from "../explanation-model.js";
import { collapseDefault, skipHidingLine } from "../model.js";
import { expandSkip, onResize, showCollapsed } from "./display.js";
import { applyReview, jumpToEntry, selectIndex } from "./files.js";
import { updateComments } from "./comments.js";
import { closeSheet } from "./conversation.js";
import { renderHeader } from "../views/header.js";
import { renderTree } from "../views/tree.js";
import {
  renderExplanationDocument,
  renderExplanationComments,
  renderExplanationStatus,
  explanationEditor,
  commentCardHosts,
} from "../views/explanation.js";
import { showOverlay } from "../views/overlay.js";
import { setupExplanationSelection } from "./explanation/selection.js";
import { syncSidePane } from "./side-pane.js";
import { confirmReference, forgetCurrentLines, reviewForUnit } from "./code-lines.js";
import { recheckLineReferences } from "../views/excerpt.js";

let closeSelection = () => {};

/**
 * 説明の下書きを覚える鍵（版とブロック）。
 * @param {number} revision
 * @param {string} blockId
 */
function explanationDraftKey(revision, blockId) {
  return `${revision}:${blockId}`;
}

/**
 * @param {number} revision
 * @param {string} blockId
 * @param {string} body
 */
function keepExplanationDraft(revision, blockId, body) {
  state.explanation.drafts.set(explanationDraftKey(revision, blockId), body);
}

/** @type {{form:HTMLFormElement, close:()=>void}|null} */
let editor = null;

/** 説明へのコメントの入力欄を開いていれば閉じる。閉じたら true。 */
export function closeExplanationEditor() {
  if (!editor) {
    return false;
  }
  editor.close();
  return true;
}

/**
 * 入力欄の見出しに出す、コメントの対象の範囲。
 * @param {import('../actions.js').EditorRequest} request
 * @param {any} block
 */
function editorScope(request, block) {
  if (request.selection) {
    return "Selected text";
  }
  if (block.part.type === "text" || block.part.type === "code" || block.part.type === "excerpt") {
    return "Whole block";
  }
  return "Whole diagram";
}

/** @param {import('../actions.js').EditorRequest} request */
export function openExplanationEditor(request) {
  closeSelection();
  closeExplanationEditor();
  const version = state.explanation.reading;
  if (!explanationInteractable() || !version) {
    return;
  }
  const section = version.sections.find((/** @type {any} */ s) =>
    s.blocks.some((/** @type {any} */ b) => b.id === request.blockId),
  );
  const block = section?.blocks.find((/** @type {any} */ b) => b.id === request.blockId);
  if (!section || !block) {
    return;
  }
  const draftKey = explanationDraftKey(version.revision, block.id);
  const { form, input, save, cancel } = explanationEditor({
    sectionTitle: section.title,
    scope: editorScope(request, block),
    quote: request.quote,
    draft: state.explanation.drafts.get(draftKey) ?? "",
  });
  const area = dom.explanationDocument;
  // 本文と一緒にスクロールさせるため、本文のスクロールする要素を基準に置く。選んだ文字は隠さず、その下に出す。
  const place = () => {
    const anchor = request.anchor();
    if (!anchor || (!anchor.width && !anchor.height)) {
      return;
    }
    const box = area.getBoundingClientRect();
    const inArea = (/** @type {number} */ y) => y - box.top + area.scrollTop;
    let top = inArea(anchor.bottom) + 8;
    // 選んだ行のすぐ下に札があれば、札を隠さないようその下へずらす。
    for (const host of commentCardHosts(block.id)) {
      const cards = host.getBoundingClientRect();
      if (inArea(cards.bottom) > top && inArea(cards.top) < top + form.offsetHeight) {
        top = inArea(cards.bottom) + 8;
      }
    }
    form.style.top = `${top}px`;
    if (!state.narrow) {
      const left = anchor.left - box.left + area.scrollLeft - 20;
      form.style.left = `${Math.max(16, Math.min(left, area.clientWidth - form.offsetWidth - 16))}px`;
    }
  };
  // 札の描き直し・Markdown の描画・幅の変化で本文がずれたら置き直す。
  const mutations = new MutationObserver(place);
  const resizes = new ResizeObserver(place);
  const close = () => {
    if (editor?.form !== form) {
      return;
    }
    editor = null;
    mutations.disconnect();
    resizes.disconnect();
    form.remove();
    if (request.returnFocus?.isConnected) {
      request.returnFocus.focus({ preventScroll: true });
    }
  };
  editor = { form, close };
  input.addEventListener("input", () => keepExplanationDraft(version.revision, block.id, input.value));
  cancel.addEventListener("click", close);
  form.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      if (!save.disabled) {
        form.requestSubmit(save);
      }
    }
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    save.disabled = true;
    const submittedBody = input.value;
    const added = await commentOnExplanation(block, submittedBody, version.revision, request.selection);
    if (added && input.value === submittedBody) {
      input.value = "";
      close();
    }
    save.disabled = false;
  });
  area.append(form);
  place();
  mutations.observe(area, { childList: true, subtree: true });
  resizes.observe(area);
  input.focus({ preventScroll: true });
  form.scrollIntoView({ block: "nearest" });
  if (state.narrow) {
    const bottom = area.getBoundingClientRect().bottom;
    const covered = form.getBoundingClientRect().bottom - bottom + 12;
    if (covered > 0) {
      area.scrollTop += covered;
    }
  }
}

/** 読者の見方の切り替えの途中か。`--live` では切り替えの中でページ側の見方の同期（syncReviewView）も走る。 */
let switching = false;

/**
 * 見方を移る。returning は読者が見方の切り替え（`Back to explanation` を含む）で移ったときだけ true にする。
 * そのときだけ、移った先の見方で覚えていたコードの面を開き直す。
 * @param {'explanation'|'code'|'page'} view
 * @param {boolean} [returning]
 */
export async function selectView(view, returning = false) {
  if (state.view === "explanation" && view !== "explanation") {
    state.explanation.scrollTop = dom.explanationDocument.scrollTop;
  }
  if (view === "explanation" && !state.explanation.reading) {
    await openLatestExplanation();
    return;
  }
  if (view === "page" && !state.review?.live) {
    return;
  }
  if (view !== "explanation" && state.review?.live) {
    switching = returning;
    try {
      actions.liveView(view);
    } finally {
      switching = false;
    }
  }
  state.view = view;
  showView(returning);
  if (view === "code" && !state.current && state.visible.length) {
    await selectIndex(0, { scrollTop: true });
  }
}

/** @param {'code'|'page'} view */
export function syncReviewView(view) {
  // ページ側の見方の切り替え（Show on page など）で Explanation から離れるときも、読み位置を覚える。
  if (state.view === "explanation") {
    state.explanation.scrollTop = dom.explanationDocument.scrollTop;
  }
  state.view = view;
  showView(switching);
}

/** @param {boolean} [returning] 読者の見方の切り替えで移ったか */
function showView(returning = false) {
  closeSelection();
  document.body.dataset.reviewView = state.view;
  dom.explanationDocument.hidden = state.view !== "explanation";
  dom.explanationToc.hidden = state.view !== "explanation";
  syncSidePane();
  if (state.drawerOpen) {
    dom.explanationToc.dataset.drawer = "open";
  } else {
    delete dom.explanationToc.dataset.drawer;
  }
  renderHeader();
  renderExplanationStatus();
  // コードの面は開いた見方のもの。読み位置は面を開いたままの列の幅で覚えたので、面を開き直してから戻す。
  actions.viewShown(state.view, returning);
  if (state.view === "explanation") {
    dom.explanationDocument.scrollTop = state.explanation.scrollTop;
  }
  if (state.view === "code") {
    renderTree();
    onResize();
  }
}

/** @param {any} review */
export async function startExplanation(review) {
  closeSelection = setupExplanationSelection();
  const history = review.explanation;
  const current = history?.versions.find(
    (/** @type {any} */ version) => version.revision === history.current_revision,
  );
  // 一覧は今の版の保存した行を版の外に持つ。api/explanation の版と同じ形にそろえる。
  state.explanation.latest = current ? { ...current, lines: history.lines ?? {} } : null;
  if (current) {
    await openLatestExplanation();
  } else {
    showView();
  }
}

export async function openLatestExplanation() {
  const version = state.explanation.latest;
  if (!version) {
    return;
  }
  try {
    await api.holdExplanation(state.explanation.screen, version.revision);
    const previous = state.explanation.reading;
    closeSelection();
    // 入力欄は本文の中にあり、描き直すと消える。下書きは入力のたびに覚えているので、先に閉じる。
    closeExplanationEditor();
    state.explanation.reading = version;
    state.explanation.notification = notificationAfterOpening(state.explanation.notification, version.revision);
    state.explanation.returnTo = false;
    renderExplanationDocument();
    actions.shownPartsReplaced();
    state.explanation.scrollTop = 0;
    state.view = "explanation";
    showView();
    if (previous && previous.revision !== version.revision) {
      await api.releaseExplanation(state.explanation.screen, previous.revision);
    }
  } catch (error) {
    showOverlay("could not open the explanation", String(error));
  }
}

/** @param {any} notice */
export async function receiveExplanation(notice) {
  try {
    const version = await api.getExplanation(notice?.revision ?? null);
    if (!state.explanation.latest || version.revision > state.explanation.latest.revision) {
      state.explanation.latest = version;
      if (version.revision !== state.explanation.reading?.revision) {
        state.explanation.notification = version;
      }
    }
    renderExplanationStatus();
    // 会話の比較値だけを取り直す。Codeの一覧を取り込む操作ではない。
    explanationChanged();
  } catch {
    /* 次の通知か再接続時に再取得する。 */
  }
}

export function explanationChanged() {
  renderExplanationComments();
}

export function explanationCodeChanged() {
  renderExplanationStatus();
  forgetCurrentLines();
  recheckLineReferences();
}

/**
 * @param {any} block
 * @param {string} body
 * @param {number} revision
 * @param {{text:string,occurrence:number}|null} [selection]
 */
async function commentOnExplanation(block, body, revision, selection = null) {
  if (!body.trim() || state.explanation.reading?.revision !== revision) {
    return false;
  }
  try {
    const comment = await api.postComment({
      op: "add_explanation",
      explanation_revision: revision,
      block_id: block.id,
      body,
      selection,
    });
    const draftKey = explanationDraftKey(revision, block.id);
    if (state.explanation.drafts.get(draftKey) === body) {
      state.explanation.drafts.delete(draftKey);
    }
    updateComments((comments) => [...comments, comment]);
    return true;
  } catch (error) {
    showOverlay("could not add the comment", String(error));
    return false;
  }
}

/** @typedef {{pressed: HTMLElement, list: HTMLElement | undefined, index: number, label: string | null}} PressedPlace */

/**
 * 押した参照のボタン（`Open in Code` かブロックの参照）の場所。会話パネルの一覧とスレッドは移る途中で描き直されるので、そこでは何番目のボタンかも覚える。
 * @param {HTMLElement | undefined} pressed
 * @returns {PressedPlace | null}
 */
function pressedPlace(pressed) {
  if (!pressed) {
    return null;
  }
  const list = [dom.cvList, dom.cvThreadBody].find((container) => container.contains(pressed));
  const index = list ? Array.from(list.querySelectorAll(".line-reference-open")).indexOf(pressed) : -1;
  return { pressed, list, index, label: pressed.getAttribute("aria-label") };
}

/**
 * 移った後、押したボタンが画面に残っていればそのまま、描き直されていれば描き直した同じボタンへフォーカスを置く。
 * どちらも無ければ（隠れた本文、閉じた面やシート）`Back to explanation` へ、それが出ていなければいまの見方のタブへ移す。
 * そのままではフォーカスが body に落ち、キーボードで続けられない。移る間に読者が画面に出ている別の操作へ
 * フォーカスを移していれば、それを奪わない。
 * @param {PressedPlace | null} place
 */
function focusAfterMove(place) {
  if (!place) {
    return;
  }
  const shown = (/** @type {Element} */ element) => element.isConnected && element.getClientRects().length > 0;
  const active = document.activeElement;
  if (active && active !== document.body && active !== place.pressed && shown(active)) {
    return;
  }
  if (shown(place.pressed)) {
    return;
  }
  const redrawn = place.list?.querySelectorAll(".line-reference-open")[place.index];
  if (redrawn instanceof HTMLElement && shown(redrawn) && redrawn.getAttribute("aria-label") === place.label) {
    redrawn.focus({ preventScroll: true });
    return;
  }
  const back = dom.explanationReturn.classList.contains("has-return") ? dom.explanationReturn : null;
  const tab = dom.viewSwitch.querySelector(`[data-review-view="${state.view}"]`);
  (back ?? (tab instanceof HTMLElement ? tab : null))?.focus({ preventScroll: true });
}

/**
 * 参照で Code の見方（Page 参照は Page の見方）へ移る。説明のブロックの参照と、抜粋・面の `Open in Code` が使う。
 * 読んでいる説明が無くても（会話パネルの返信から）移れる。`Back to explanation` は EXPLANATION の見方から
 * 移ったときだけ出す。
 * @param {any} reference
 * @param {HTMLElement} [pressed] 押した参照（`Open in Code` かブロックの参照）。移った後の画面に無ければ、フォーカスを移す
 */
export async function followExplanationReference(reference, pressed) {
  const place = pressedPlace(pressed);
  const unavailable = (/** @type {string} */ reason) =>
    showOverlay("Reference unavailable for this display version", reason);
  // 狭い画面の会話パネルは画面いっぱいのシートなので、その中から移ったら閉じて移った先を見せる（R-NARROW）。
  const revealMoved = () => {
    if (state.narrow && state.conversation.sheetOpen) {
      closeSheet();
    }
  };
  const version = state.explanation.reading;
  const fromExplanation = state.view === "explanation" && Boolean(version);
  if (fromExplanation) {
    state.explanation.scrollTop = dom.explanationDocument.scrollTop;
  }
  // Code・Page の見方へ移り始めたら、押したボタンは隠れうる。理由を出して止まっても、移り切ったときと同じくフォーカスを決める。
  let leftView = false;
  try {
    if (fromExplanation) {
      await api.holdExplanation(state.explanation.screen, version.revision);
    }
    if (reference.type === "page") {
      if (!state.review?.live) {
        unavailable("Page is available only in a live review.");
        return;
      }
      if (fromExplanation) {
        state.explanation.returnTo = true;
      }
      leftView = true;
      actions.liveView("page", reference.url);
      state.view = "page";
      showView();
      revealMoved();
      return;
    }
    const review = reviewForUnit(reference.unit);
    // 最新一覧の取得は、参照移動だけで読者が選んだCodeの世代を変えてしまう。
    const resolved = await confirmReference(reference);
    if (!resolved.entry) {
      unavailable(resolved.reason ?? "");
      return;
    }
    const entry = resolved.entry;
    // 会話パネルから移るときは、前に説明から移って残っている戻る操作を消さない。
    if (fromExplanation) {
      state.explanation.returnTo = true;
    }
    if (review !== state.review) {
      applyReview(review, false);
    }
    leftView = true;
    await selectView("code");
    await jumpToEntry(entry);
    if (!state.cache.has(fileCacheKey(entry))) {
      unavailable("The target content could not be loaded.");
      return;
    }
    if (reference.start_line !== null) {
      const after = resolveCodeReference(
        reference,
        review,
        state.codeToken,
        state.cache.get(fileCacheKey(entry)),
      );
      if (after.reason) {
        unavailable(after.reason);
        return;
      }
      // ファイルが畳まれていれば（ノイズのファイルは既定で畳む）、行が無いので開く。指した行が
      // 折りたたみの中なら、その折りたたみも開いてから移る（開かないと移った先が分からない）。
      if (collapseDefault(entry.file, state.collapsedOverrides)) {
        showCollapsed(entry);
      }
      const fold = skipHidingLine(state.rows, reference.side, reference.start_line);
      if (fold >= 0) {
        await expandSkip(fold);
      }
      await jumpToEntry(entry, { side: reference.side, line: reference.start_line });
    }
    revealMoved();
  } catch (error) {
    unavailable(String(error));
  } finally {
    if (leftView) {
      focusAfterMove(place);
    }
  }
}

/** @param {any} comment */
export async function showExplanationComment(comment) {
  try {
    const revision = comment.explanation.revision;
    await api.holdExplanation(state.explanation.screen, revision);
    const version = await api.getExplanation(revision);
    const previous = state.explanation.reading;
    closeSelection();
    closeExplanationEditor();
    state.explanation.reading = version;
    renderExplanationDocument();
    actions.shownPartsReplaced();
    state.view = "explanation";
    showView();
    document
      .getElementById(explanationElementId("block", comment.explanation.block_id))
      ?.scrollIntoView();
    if (previous && previous.revision !== revision) {
      await api.releaseExplanation(state.explanation.screen, previous.revision);
    }
  } catch (error) {
    showOverlay("could not open the original explanation", String(error));
  }
}
