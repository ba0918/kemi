// @ts-check
// 要素そのものと、要素を作る道具。import したときに document を引く（index.html が
// type="module" で読むので、このとき DOM は出来ている）。ほかのモジュールは import しない。

/**
 * @param {string} selector
 * @returns {HTMLElement}
 */
function must(selector) {
  return /** @type {HTMLElement} */ (document.querySelector(selector));
}

export const dom = {
  viewSwitch: must('#review-views'),
  explanationToc: must('#explanation-toc'),
  layout: must('.layout'),
  sideSplitter: must('#side-splitter'),
  sideToggle: /** @type {HTMLButtonElement} */ (must('#side-toggle')),
  explanationDocument: must('#explanation-document'),
  explanationStatus: must('#explanation-status'),
  explanationUpdate: /** @type {HTMLButtonElement} */ (must('#explanation-update')),
  explanationReturn: /** @type {HTMLButtonElement} */ (must('#explanation-return')),
  detailsTitle: must("#details-title"),
  displayOptions: must("#display-options"),
  menuDetails: must("#menu-details"),
  finishMenu: must("#finish-menu"),
  finishSummary: must("#finish-summary"),
  btnFinish: /** @type {HTMLButtonElement} */ (must("#btn-finish")),
  title: must("#review-title"),
  subtitle: must("#review-subtitle"),
  unitSwitch: must("#unit-switch"),
  meta: must("#review-meta"),
  notes: must("#review-notes"),
  btnMore: /** @type {HTMLButtonElement} */ (must("#btn-more")),
  viewMenu: must("#view-menu"),
  menuWrap: /** @type {HTMLButtonElement} */ (must("#menu-wrap")),
  menuFocus: /** @type {HTMLButtonElement} */ (must("#menu-focus")),
  menuSort: /** @type {HTMLButtonElement} */ (must("#menu-sort")),
  menuTheme: /** @type {HTMLButtonElement} */ (must("#menu-theme")),
  menuThemeLabel: must("#menu-theme-label"),
  menuComments: /** @type {HTMLButtonElement} */ (must("#menu-comments")),
  titleSheet: must("#title-sheet"),
  sheetTitle: must("#sheet-title"),
  sheetSubtitle: must("#sheet-subtitle"),
  sheetMeta: must("#sheet-meta"),
  sheetNotes: must("#sheet-notes"),
  progress: must("#progress"),
  progressBar: must("#progress-bar"),
  progressText: must("#progress-text"),
  ruler: must("#ruler"),
  rulerCanvas: /** @type {HTMLCanvasElement} */ (must("#ruler-canvas")),
  rulerView: must("#ruler-view"),
  nav: must("#nav"),
  navPrev: /** @type {HTMLButtonElement} */ (must("#nav-prev")),
  navNext: /** @type {HTMLButtonElement} */ (must("#nav-next")),
  navPos: must("#nav-pos"),
  toast: must("#toast"),
  tree: must("#tree"),
  btnTree: /** @type {HTMLButtonElement} */ (must("#btn-tree")),
  drawerScrim: must("#drawer-scrim"),
  groupHeader: must("#group-header"),
  fileHeader: must("#file-header"),
  floating: must("#floating-threads"),
  notice: must("#notice"),
  viewport: must("#diff-viewport"),
  content: must("#diff-content"),
  renderedDoc: must("#rendered-doc"),
  horizontal: must("#horizontal-scroll"),
  horizontalWidth: must("#horizontal-scroll-width"),
  btnUnified: /** @type {HTMLButtonElement} */ (must("#btn-unified")),
  btnSplit: /** @type {HTMLButtonElement} */ (must("#btn-split")),
  btnWrap: /** @type {HTMLButtonElement} */ (must("#btn-wrap")),
  chipFocus: /** @type {HTMLButtonElement} */ (must("#chip-focus")),
  chipSort: /** @type {HTMLButtonElement} */ (must("#chip-sort")),
  btnTheme: /** @type {HTMLButtonElement} */ (must("#btn-theme")),
  themeLabel: must("#theme-label"),
  btnComments: /** @type {HTMLButtonElement} */ (must("#btn-comments")),
  commentCount: must("#comment-count"),
  updateBadge: /** @type {HTMLButtonElement} */ (must("#update-badge")),
  conversation: must("#conversation"),
  cvResizer: must("#cv-resizer"),
  cvRail: /** @type {HTMLButtonElement} */ (must("#cv-rail")),
  railCode: /** @type {HTMLButtonElement} */ (must("#rail-code")),
  cpResizer: must("#cp-resizer"),
  codePanel: must("#code-panel"),
  cpTitle: must("#cp-title"),
  cpFrom: must("#cp-from"),
  cpName: must("#cp-name"),
  cpClose: /** @type {HTMLButtonElement} */ (must("#cp-close")),
  cpPrev: /** @type {HTMLButtonElement} */ (must("#cp-prev")),
  cpNext: /** @type {HTMLButtonElement} */ (must("#cp-next")),
  cpPos: must("#cp-pos"),
  cpCards: must("#cp-cards"),
  railStatus: must("#rail-status"),
  cvUnread: must("#cv-unread"),
  railHand: /** @type {HTMLButtonElement} */ (must("#rail-hand")),
  railHandCount: must("#rail-hand-count"),
  railHandNote: must("#rail-hand-note"),
  railHandInfo: must("#rail-hand-info"),
  cvClose: /** @type {HTMLButtonElement} */ (must("#cv-close")),
  agentStatus: must("#agent-status"),
  cvHeadUnread: must("#cv-head-unread"),
  cvOtherNew: /** @type {HTMLButtonElement} */ (must("#cv-other-new")),
  cvList: must("#cv-list"),
  cvFilter: must("#cv-filter"),
  cvItems: must("#cv-items"),
  cvCompose: /** @type {HTMLFormElement} */ (must("#cv-compose")),
  cvMessage: /** @type {HTMLTextAreaElement} */ (must("#cv-message")),
  cvComposeActions: must("#cv-compose-actions"),
  cvThread: must("#cv-thread"),
  cvThreadHead: must("#cv-thread-head"),
  cvThreadBody: must("#cv-thread-body"),
  cvReply: /** @type {HTMLFormElement} */ (must("#cv-reply")),
  cvReplyText: /** @type {HTMLTextAreaElement} */ (must("#cv-reply-text")),
  cvReplyActions: must("#cv-reply-actions"),
  cvNewer: /** @type {HTMLButtonElement} */ (must("#cv-newer")),
  btnHand: /** @type {HTMLButtonElement} */ (must("#btn-hand")),
  handCount: must("#hand-count"),
  handNote: must("#hand-note"),
  submitApproved: /** @type {HTMLButtonElement} */ (must("#btn-approve")),
  submitChanges: /** @type {HTMLButtonElement} */ (must("#btn-changes")),
  modal: must("#modal"),
  modalTitle: must("#modal-title"),
  modalBody: must("#modal-body"),
  modalOk: /** @type {HTMLButtonElement} */ (must("#modal-ok")),
  modalCancel: /** @type {HTMLButtonElement} */ (must("#modal-cancel")),
  modalClose: /** @type {HTMLButtonElement} */ (must("#modal-close")),
  modalRow: must("#modal-row"),
  overlay: must("#overlay"),
  overlayCard: must("#overlay-card"),
};

/**
 * @param {string} tag
 * @param {string} [className]
 * @returns {HTMLElement}
 */
export function el(tag, className) {
  const element = document.createElement(tag);
  if (className) {
    element.className = className;
  }
  return element;
}

/**
 * @param {string} className
 * @returns {HTMLButtonElement}
 */
export function button(className) {
  const element = /** @type {HTMLButtonElement} */ (el("button", className));
  element.type = "button";
  return element;
}

/**
 * @param {string} tag
 * @param {string} className
 * @param {string} text
 * @returns {HTMLElement}
 */
export function textEl(tag, className, text) {
  const element = el(tag, className);
  element.textContent = text;
  return element;
}

export const DIR_ICON =
  '<svg class="fi" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><path d="M1.5 3.5h4l1.5 2h7.5v7h-13z"/></svg>';

export const COMMENT_ICON =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4"><path d="M2.5 3.5h11v7h-6l-3 3v-3h-2z"/></svg>';

export const COPY_ICON =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="5.5" y="5.5" width="8" height="9" rx="1.5"/><path d="M10.5 5.5V3a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v7A1.5 1.5 0 0 0 4 11.5h1.5"/></svg>';

export const EXPAND_ICON =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><path d="M3 5.5 8 10l5-4.5"/><path d="M3 2.5h10"/></svg>';

export const CODE_ICON =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4"><path d="M4.5 4 2 8l2.5 4M11.5 4 14 8l-2.5 4M9.5 2.5l-3 11"/></svg>';

/** 閉じる操作の × の印（R-VIEW）。index.html の閉じるボタンも同じ印を直に持つ。 */
export const CLOSE_ICON =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8"/></svg>';

export const ORIGIN_ICON =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4"><circle cx="4" cy="4" r="1.8"/><circle cx="4" cy="12" r="1.8"/><circle cx="12" cy="8" r="1.8"/><path d="M4 5.8v4.4M5.6 4.8 10.4 7.2"/></svg>';

/**
 * 解析済みのアイコン。ツリーの項目ごとに markup を解析し直さず、複製して使う。
 * @type {Map<string, SVGElement>}
 */
const parsedIcons = new Map();

/**
 * @param {string} markup
 * @returns {SVGElement}
 */
export function svgIcon(markup) {
  let icon = parsedIcons.get(markup);
  if (!icon) {
    const template = document.createElement("template");
    template.innerHTML = markup;
    icon = /** @type {SVGElement} */ (template.content.firstElementChild);
    parsedIcons.set(markup, icon);
  }
  return /** @type {SVGElement} */ (icon.cloneNode(true));
}

/**
 * @param {string} title
 * @param {string} markup
 * @returns {HTMLButtonElement}
 */
export function iconButton(title, markup) {
  const element = button("iconbtn");
  element.title = title;
  element.setAttribute("aria-label", title);
  element.append(svgIcon(markup));
  return element;
}

/**
 * 重ねた画面と閉じられる面に共通の、見出しの行の右端に置く × のボタン（R-VIEW）。
 * @param {string} [label]
 * @returns {HTMLButtonElement}
 */
export function closeButton(label = "Close") {
  const element = button("dialog-close");
  element.title = label;
  element.setAttribute("aria-label", label);
  element.append(svgIcon(CLOSE_ICON));
  return element;
}

/**
 * @param {HTMLElement} parent
 * @param {import("./model.js").Segment[]|null|undefined} segments
 * @param {string|null|undefined} fallback
 */
export function appendSegments(parent, segments, fallback) {
  if (!segments || segments.length === 0) {
    parent.append(document.createTextNode(fallback ?? ""));
    return;
  }
  for (const segment of segments) {
    if (segment.changed) {
      const mark = el("span", "changed");
      mark.textContent = segment.text;
      parent.append(mark);
    } else {
      parent.append(document.createTextNode(segment.text));
    }
  }
}

/**
 * 文字列をクリップボードへ写す。写せたら null、写せなければその理由を返す（R-SERVE）。ループバック以外の
 * アドレスや名前で開いた平文 HTTP のページには navigator.clipboard が無いので、無いか失敗したときは
 * document.execCommand('copy') で写す。
 * @param {string} text
 * @returns {Promise<string | null>}
 */
export async function copyText(text) {
  const clipboard = /** @type {Clipboard | undefined} */ (navigator.clipboard);
  if (!clipboard) {
    // await を挟まずに写す。古い方式を、押した操作の処理の中でしか受け付けないブラウザがある。
    return copyByCommand(text) ? null : "this browser does not allow copying from this page";
  }
  try {
    await clipboard.writeText(text);
    return null;
  } catch (error) {
    return copyByCommand(text) ? null : String(error);
  }
}

/**
 * 古い方式で写す。textarea を選ぶ形にしないのは、フォーカスが移り、改行（CRLF）も変わるため。
 * @param {string} text
 * @returns {boolean} 写せたか
 */
function copyByCommand(text) {
  const selection = getSelection();
  const ranges = selection ? Array.from({ length: selection.rangeCount }, (_, index) => selection.getRangeAt(index)) : [];
  const focused = document.activeElement;
  // 何かを選んでいないと写さないブラウザがあるので、見えない所に置いて選ぶ。空文字を写すときも
  // 選ぶものが要るので、空白を置く（写す文字列は copy イベントで書くので、置いた文字は写らない）。
  const source = el("span");
  source.textContent = text || " ";
  Object.assign(source.style, { position: "fixed", top: "0", clipPath: "inset(50%)", whiteSpace: "pre", userSelect: "text", webkitUserSelect: "text" });
  /** @param {ClipboardEvent} event */
  const write = (event) => {
    event.clipboardData?.setData("text/plain", text);
    event.preventDefault();
    event.stopPropagation();
  };
  document.addEventListener("copy", write, true);
  document.body.append(source);
  try {
    const range = document.createRange();
    range.selectNodeContents(source);
    selection?.removeAllRanges();
    selection?.addRange(range);
    return document.execCommand("copy");
  } catch {
    return false;
  } finally {
    document.removeEventListener("copy", write, true);
    source.remove();
    selection?.removeAllRanges();
    for (const range of ranges) {
      selection?.addRange(range);
    }
    if (focused instanceof HTMLElement && focused !== document.activeElement) {
      focused.focus({ preventScroll: true });
    }
  }
}

/**
 * 描き直しで作り直す操作にフォーカスがあれば、その操作の鍵（data-focus-key）。
 * 作り直した後に同じ鍵の要素へフォーカスを戻し、キーボードの操作を続けられるようにする。
 * @param {HTMLElement} container
 * @returns {string | null}
 */
export function focusKeyWithin(container) {
  const active = document.activeElement;
  if (!(active instanceof HTMLElement) || !container.contains(active)) {
    return null;
  }
  return active.dataset.focusKey ?? null;
}

/**
 * @param {HTMLElement} container
 * @param {string | null} key
 */
export function restoreFocusKey(container, key) {
  if (!key) {
    return;
  }
  const next = container.querySelector(`[data-focus-key="${CSS.escape(key)}"]`);
  if (next instanceof HTMLElement && next !== document.activeElement) {
    next.focus({ preventScroll: true });
  }
}

/**
 * 描き直しでエディタや返信の欄を作り直す前に、フォーカス中の欄と選択位置を覚える。
 * @param {HTMLElement} container
 * @returns {{ field: string, start: number, end: number } | null}
 */
export function captureEditorFocus(container) {
  const active = document.activeElement;
  if (!(active instanceof HTMLTextAreaElement)) {
    return null;
  }
  const field = active.dataset.editorField;
  if (!field || !container.contains(active)) {
    return null;
  }
  return { field, start: active.selectionStart, end: active.selectionEnd };
}

/**
 * @param {HTMLElement} container
 * @param {{ field: string, start: number, end: number } | null} focus
 */
export function restoreEditorFocus(container, focus) {
  if (!focus) {
    return;
  }
  const field = container.querySelector(
    `[data-editor-field="${focus.field}"]`,
  );
  if (!(field instanceof HTMLTextAreaElement)) {
    return;
  }
  field.focus({ preventScroll: true });
  field.setSelectionRange(focus.start, focus.end);
}
