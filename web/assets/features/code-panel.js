// @ts-check
// 図の要素から開くコードの面（R-EXPLANATION-CODE-PANEL）。開く、前後の要素へ移る、閉じる、タブ、幅、見方の切り替え。
// 面を開いても見方、読み位置、ファイルの Seen は変えない。列の幅が変わって本文が折り返し直しても、
// 押した要素が画面の同じ高さに残るように、本文のスクロールを合わせる。
// 面は開いた見方のもの。ほかの見方へ移ると覚えて閉じ、その見方へ戻ると開き直す。
import { dom } from "../dom.js";
import { CONVERSATION_MAX_WIDTH, CONVERSATION_MIN_WIDTH, state } from "../state.js";
import { elementStep, findShownPart, panelMemory, referencedElements, shownParts } from "../element-references.js";
import { rightColumnKeyWidth } from "../model.js";
import { saveCodePanelWidth, saveConversationOpen } from "../storage.js";
import { renderConversation } from "../views/conversation.js";
import { renderCodePanel, renderColumn } from "../views/code-panel.js";
import { findElementLink } from "../views/diagrams/elements.js";
import { onResize } from "./display.js";
import { conversationRevealed } from "./conversation.js";

/** @typedef {import("../content-types.js").ContentPart} ContentPart */
/** @typedef {import("../content-types.js").PartLines} PartLines */

/** 面に出している要素を描いた SVG の要素。閉じたらここへフォーカスを返す。 */
/** @type {Element | null} */
let origin = null;

/**
 * ほかの見方へ移ったときに閉じた面。見方ごとに 1 つ。
 * @typedef {{view: "explanation" | "code" | "page", part: ContentPart, key: string | null, element: string, tab: "code" | "conversation"}} ParkedPanel
 * @type {{viewChanged: (open: ParkedPanel | null, view: "explanation" | "code" | "page", returning: boolean) => ParkedPanel | null}}
 */
const parked = panelMemory();

/** いま出しうるパーツ（読んでいる説明、スレッドの引用、返信・発言）。 */
function candidates() {
  return shownParts(state.explanation.reading, state.allComments, state.messages);
}

/** 面に出している要素を描いた要素。図が描き直されていれば、いま描いてある要素に替える。 */
function currentOrigin() {
  const panel = state.codePanel;
  if (!origin?.isConnected && panel.part && panel.element !== null) {
    origin = findElementLink(panel.part, panel.element) ?? origin;
  }
  return origin;
}

/** @param {Element} element */
function scrollParent(element) {
  for (let node = element.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if ((overflow === "auto" || overflow === "scroll") && node.scrollHeight > node.clientHeight) {
      return node;
    }
  }
  return null;
}

/**
 * 列の幅を変える前に、要素の画面上の高さを覚える。変えた後に呼ぶ関数を返す。
 * @param {Element | null} element
 * @param {() => void} change
 */
function keepPosition(element, change) {
  const scroller = element?.isConnected ? scrollParent(element) : null;
  const before = scroller && element ? element.getBoundingClientRect().top : 0;
  change();
  if (scroller && element?.isConnected) {
    scroller.scrollTop += element.getBoundingClientRect().top - before;
  }
}

function layoutChanged() {
  if (!state.narrow && state.view === "code") {
    onResize();
  }
}

/**
 * 要素の下の端のうち、画面に描かれる所。図の面の外へパンで外れた要素（別表示の中では押せる）は、
 * 切り取る面の端までにする。
 * @param {Element} element
 * @param {Element} scroller
 */
function shownBottom(element, scroller) {
  let bottom = element.getBoundingClientRect().bottom;
  for (let node = element.parentElement; node && node !== scroller; node = node.parentElement) {
    if (getComputedStyle(node).overflowY !== "visible") {
      const clip = node.getBoundingClientRect();
      bottom = Math.min(Math.max(bottom, clip.top), clip.bottom);
    }
  }
  return bottom;
}

/** 狭い画面で、押した要素が下からのシートに隠れるなら、シートの上に見えるまで本文を送る。 */
function keepAboveSheet() {
  const element = currentOrigin();
  if (!state.narrow || !element?.isConnected || dom.codePanel.hidden) {
    return;
  }
  const scroller = scrollParent(element);
  if (!scroller) {
    return;
  }
  const bottom = shownBottom(element, scroller);
  const sheetTop = dom.conversation.getBoundingClientRect().top;
  if (bottom > sheetTop - 12) {
    scroller.scrollTop += bottom - (sheetTop - 12);
  }
}

/**
 * 図の要素のコードを面に出す。会話パネルを開いていれば、右の列をコードの面に替える（会話は Conversation のタブに残る）。
 * @param {ContentPart} part 印を足す前のパーツ
 * @param {PartLines | null} lines そのパーツの保存した行
 * @param {string} id 要素の ID
 * @param {Element} element 押した要素
 */
export function openElementCode(part, lines, id, element) {
  const panel = state.codePanel;
  if (!panel.open) {
    panel.conversationBefore = state.narrow ? state.conversation.sheetOpen : state.conversation.panelOpen;
  }
  origin = element;
  keepPosition(element, () => {
    panel.open = true;
    panel.tab = "code";
    panel.part = part;
    panel.lines = lines;
    panel.element = id;
    panel.view = state.view;
    panel.key = candidates().find((candidate) => candidate.part === part)?.key ?? null;
    renderConversation();
    renderCodePanel();
    layoutChanged();
  });
  keepAboveSheet();
  dom.cpTitle.focus({ preventScroll: true });
}

/**
 * 同じ図の、参照を持つ前か後の要素へ移る。
 * @param {-1 | 1} direction
 */
export function stepElement(direction) {
  const panel = state.codePanel;
  if (!panel.open || !panel.part || panel.element === null) {
    return;
  }
  const step = elementStep(referencedElements(panel.part), panel.element);
  const next = direction < 0 ? step.previous : step.next;
  if (next === null) {
    return;
  }
  const svg = currentOrigin()?.closest("svg");
  const target = svg?.querySelector(`[data-element-id="${CSS.escape(next)}"]`) ?? findElementLink(panel.part, next);
  if (target) {
    origin = target;
  }
  panel.element = next;
  renderCodePanel();
  keepAboveSheet();
  const button = direction < 0 ? dom.cpPrev : dom.cpNext;
  (button.disabled ? dom.cpTitle : button).focus({ preventScroll: true });
}

/** 面を閉じた状態にする。右の列は開く前の会話パネルの状態に戻す。 */
function shut() {
  const panel = state.codePanel;
  const conversation = panel.conversationBefore;
  panel.open = false;
  panel.tab = "code";
  panel.part = null;
  panel.lines = null;
  panel.element = null;
  panel.key = null;
  if (state.narrow) {
    state.conversation.sheetOpen = conversation;
  } else {
    state.conversation.panelOpen = conversation;
    saveConversationOpen(conversation);
  }
  conversationRevealed();
  renderConversation();
  renderCodePanel();
  layoutChanged();
}

/** 面を閉じ、右の列を開く前の会話パネルの状態に戻す。 */
export function closeCodePanel() {
  const panel = state.codePanel;
  if (!panel.open) {
    return;
  }
  const element = currentOrigin();
  const part = panel.part;
  const id = panel.element;
  origin = null;
  keepPosition(element, () => shut());
  if (element instanceof SVGElement && element.isConnected) {
    element.focus({ preventScroll: true });
  } else if (part && id !== null) {
    focusRedrawnLink(part, id);
  }
}

/** 閉じた後に描き直した図を待つ、アニメーションのフレームの数の上限。 */
const REDRAW_FRAMES = 30;

/**
 * 閉じると会話パネルのスレッドを描き直し、返信・発言の図はその後のフレームで描かれるので、押した要素はもう無い。
 * 描き直した図の同じ要素が出たらそこへ、出なければ Conversation のタブへフォーカスを移す（body に落とさない）。
 * 待つ間に読者がほかの操作へフォーカスを移していれば、奪わない。
 * @param {ContentPart} part
 * @param {string} id
 */
function focusRedrawnLink(part, id) {
  /** @param {number} left */
  const step = (left) => {
    const active = document.activeElement;
    // 閉じた面の中にあったフォーカスは、隠れた要素に残ったままのことがある。それは読者が選んだ操作ではない。
    if (active && active !== document.body && active.isConnected && active.getClientRects().length > 0) {
      return;
    }
    const link = findElementLink(part, id);
    if (link instanceof SVGElement) {
      link.focus({ preventScroll: true });
    } else if (left > 0) {
      requestAnimationFrame(() => step(left - 1));
    } else if (dom.cvRail.getClientRects().length > 0) {
      dom.cvRail.focus({ preventScroll: true });
    }
  };
  requestAnimationFrame(() => step(REDRAW_FRAMES));
}

/** 右の列の Code のタブ。会話パネルから、面に出していた要素へ戻る。 */
export function showCodeTab() {
  if (!state.codePanel.open || state.codePanel.tab === "code") {
    return;
  }
  keepPosition(currentOrigin(), () => {
    state.codePanel.tab = "code";
    renderConversation();
    renderCodePanel();
    layoutChanged();
  });
}

/**
 * 見方が変わった。面を開いた見方から離れたら、面を覚えて閉じる（右の列は × で閉じたときと同じになる）。
 * 戻る操作で面を覚えている見方へ戻ったら、同じ要素とタブで開き直す。要素が消えていれば開き直さない。
 * ほかの移り方（コメントしたブロックへ移る、最新の説明を開く、読者の切り替えに伴わない `--live` の見方の同期など）では
 * 開き直さず、その見方の面を忘れる。
 * 読み位置とフォーカスは変えない（見方が戻す読み位置は、面を開いたままの列の幅で覚えたものなので、
 * 見方がそれを戻す前に呼ぶ）。
 * @param {"explanation" | "code" | "page"} view
 * @param {boolean} returning `Back to explanation` か見方の切り替えで移ったか
 */
export function followView(view, returning) {
  const panel = state.codePanel;
  /** @type {ParkedPanel | null} */
  const open = panel.open && panel.part && panel.element !== null
    ? { view: panel.view, part: panel.part, key: panel.key, element: panel.element, tab: panel.tab }
    : null;
  const reopen = parked.viewChanged(open, view, returning);
  if (open && open.view !== view) {
    origin = null;
    shut();
  }
  const found = reopen && findShownPart(candidates(), reopen);
  if (!reopen || !found) {
    return;
  }
  panel.conversationBefore = state.narrow ? state.conversation.sheetOpen : state.conversation.panelOpen;
  panel.open = true;
  panel.tab = reopen.tab;
  panel.part = found.part;
  panel.lines = found.lines;
  panel.element = reopen.element;
  panel.view = view;
  panel.key = found.key;
  if (reopen.tab === "conversation") {
    if (state.narrow) {
      state.conversation.sheetOpen = true;
    } else {
      state.conversation.panelOpen = true;
      saveConversationOpen(true);
    }
  }
  origin = findElementLink(found.part, reopen.element);
  conversationRevealed();
  renderConversation();
  renderCodePanel();
  layoutChanged();
}

/**
 * 読んでいる説明の版か、コメント・発言の一覧を入れ替えた。開いている面の図を、入れ替えた後に出しうるパーツから
 * 同じ場所で探し直して替える（面の印と Prev / Next が、描き直した図と同じパーツを指すように）。その要素が消えたか
 * 参照を持たなくなっていれば、見方を戻したときに開き直さないのと同じく、面を閉じる。
 */
export function followShownParts() {
  const panel = state.codePanel;
  if (!panel.open || !panel.part || panel.element === null) {
    return;
  }
  const found = findShownPart(candidates(), { part: panel.part, key: panel.key, element: panel.element });
  if (!found) {
    closeCodePanel();
    return;
  }
  if (found.part === panel.part && found.lines === panel.lines) {
    return;
  }
  panel.part = found.part;
  panel.lines = found.lines;
  panel.key = found.key;
  origin = findElementLink(found.part, panel.element);
  renderCodePanel();
}

/** いま出している面の幅。右の列の左の縁からタブの列まで（幅を覚える値と同じ測り方）。 */
function shownWidth() {
  const tabs = dom.railCode.parentElement;
  return dom.conversation.getBoundingClientRect().width - (tabs ? tabs.getBoundingClientRect().width : 0);
}

/**
 * 境界に、いま出ている面の幅と、掴んで変えられる範囲を映す。窓が狭いと、面は覚えた幅より狭く出る
 * （style.css の --cp-shown）。そのときも出ている幅を伝え、範囲の下限はその幅を超えないようにする。
 */
function syncResizerValue() {
  if (dom.codePanel.hidden) {
    return;
  }
  const now = Math.round(shownWidth());
  dom.cpResizer.setAttribute("aria-valuenow", String(now));
  dom.cpResizer.setAttribute("aria-valuemin", String(Math.min(CONVERSATION_MIN_WIDTH, now)));
  dom.cpResizer.setAttribute("aria-valuemax", String(CONVERSATION_MAX_WIDTH));
}

/** 面の大きさが変わる（開く、掴んで変える、窓の幅が変わる）たびに境界の値を合わせる。起動時に 1 回だけ呼ぶ。 */
export function setupCodePanelResizer() {
  const observer = new ResizeObserver(syncResizerValue);
  observer.observe(dom.codePanel);
  observer.observe(dom.conversation);
}

/** @param {number} width */
function resizeTo(width) {
  state.codePanel.width = Math.min(CONVERSATION_MAX_WIDTH, Math.max(CONVERSATION_MIN_WIDTH, width));
  renderColumn();
  layoutChanged();
}

/**
 * 境界を掴んで面の幅を変える。幅は離したときに覚える。
 * @param {PointerEvent} event
 */
export function startCodePanelResize(event) {
  if (state.narrow || !state.codePanel.open || event.button !== 0) {
    return;
  }
  event.preventDefault();
  const handle = dom.cpResizer;
  handle.focus({ preventScroll: true });
  const startX = event.clientX;
  const startWidth = shownWidth();
  handle.setPointerCapture(event.pointerId);
  handle.classList.add("dragging");
  /** @param {PointerEvent} move */
  const onMove = (move) => resizeTo(startWidth + (startX - move.clientX));
  const onUp = () => {
    handle.classList.remove("dragging");
    handle.removeEventListener("pointermove", onMove);
    handle.removeEventListener("pointerup", onUp);
    handle.removeEventListener("pointercancel", onUp);
    saveCodePanelWidth(state.codePanel.width);
  };
  handle.addEventListener("pointermove", onMove);
  handle.addEventListener("pointerup", onUp);
  handle.addEventListener("pointercancel", onUp);
}

/**
 * 境界にフォーカスして、矢印・Home・End で面の幅を変える。
 * @param {KeyboardEvent} event
 */
export function onCodePanelResizerKey(event) {
  if (state.narrow || !state.codePanel.open) {
    return;
  }
  const width = rightColumnKeyWidth(event.key, shownWidth(), CONVERSATION_MIN_WIDTH, CONVERSATION_MAX_WIDTH);
  if (width !== null) {
    event.preventDefault();
    resizeTo(width);
    saveCodePanelWidth(state.codePanel.width);
  }
}
