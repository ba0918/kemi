// @ts-check
// 図の要素から開くコードの面（R-EXPLANATION-CODE-PANEL）。開く、前後の要素へ移る、閉じる、タブ、幅。
// 面を開いても見方、読み位置、ファイルの Seen は変えない。列の幅が変わって本文が折り返し直しても、
// 押した要素が画面の同じ高さに残るように、本文のスクロールを合わせる。
import { dom } from "../dom.js";
import { CONVERSATION_MAX_WIDTH, CONVERSATION_MIN_WIDTH, state } from "../state.js";
import { elementStep, referencedElements } from "../element-references.js";
import { rightColumnKeyWidth } from "../model.js";
import { saveCodePanelWidth, saveConversationOpen } from "../storage.js";
import { renderConversation } from "../views/conversation.js";
import { renderCodePanel, renderColumn } from "../views/code-panel.js";
import { onResize } from "./display.js";

/** @typedef {import("../content-types.js").ContentPart} ContentPart */
/** @typedef {import("../content-types.js").PartLines} PartLines */

/** 面に出している要素を描いた SVG の要素。閉じたらここへフォーカスを返す。 */
/** @type {Element | null} */
let origin = null;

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
  if (!state.narrow || !origin?.isConnected || dom.codePanel.hidden) {
    return;
  }
  const scroller = scrollParent(origin);
  if (!scroller) {
    return;
  }
  const bottom = shownBottom(origin, scroller);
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
  const svg = origin?.closest("svg");
  const target = svg?.querySelector(`[data-element-id="${CSS.escape(next)}"]`) ?? null;
  if (target) {
    origin = target;
  }
  panel.element = next;
  renderCodePanel();
  keepAboveSheet();
  const button = direction < 0 ? dom.cpPrev : dom.cpNext;
  (button.disabled ? dom.cpTitle : button).focus({ preventScroll: true });
}

/** 面を閉じ、右の列を開く前の会話パネルの状態に戻す。 */
export function closeCodePanel() {
  const panel = state.codePanel;
  if (!panel.open) {
    return;
  }
  const element = origin;
  origin = null;
  keepPosition(element, () => {
    panel.open = false;
    panel.tab = "code";
    panel.part = null;
    panel.lines = null;
    panel.element = null;
    if (state.narrow) {
      state.conversation.sheetOpen = panel.conversationBefore;
    } else {
      state.conversation.panelOpen = panel.conversationBefore;
      saveConversationOpen(panel.conversationBefore);
    }
    renderConversation();
    renderCodePanel();
    layoutChanged();
  });
  if (element instanceof SVGElement && element.isConnected) {
    element.focus({ preventScroll: true });
  }
}

/** 右の列の Code のタブ。会話パネルから、面に出していた要素へ戻る。 */
export function showCodeTab() {
  if (!state.codePanel.open || state.codePanel.tab === "code") {
    return;
  }
  keepPosition(origin, () => {
    state.codePanel.tab = "code";
    renderConversation();
    renderCodePanel();
    layoutChanged();
  });
}

/** いま出している面の幅。右の列の左の縁からタブの列まで（幅を覚える値と同じ測り方）。 */
function shownWidth() {
  const tabs = dom.railCode.parentElement;
  return dom.conversation.getBoundingClientRect().width - (tabs ? tabs.getBoundingClientRect().width : 0);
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
