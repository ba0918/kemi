// @ts-check
// 抜粋のブロックと、保存した行の 1 列の差分（R-EXPLANATION-EXCERPT、R-EXPLANATION-CODE-PANEL）。
import { actions } from "../actions.js";
import { button, el, textEl, svgIcon, COMMENT_ICON } from "../dom.js";
import { foldSavedLines } from "../explanation-model.js";

/** @typedef {import('../content-types.js').LineReference} LineReference */
/** @typedef {import('../content-types.js').SavedLine} SavedLine */

/** 参照の場所の文言。パスと行の範囲と側。 */
/** @param {LineReference} reference */
export function lineLocation(reference) {
  return `${reference.path}:${reference.start_line}–${reference.end_line} (${reference.side})`;
}

const SIGNS = { unchanged: "", add: "+", delete: "−" };

/** @param {SavedLine} line @param {number} index 保存した行の中の位置。色付けした HTML をこの位置から引く */
function savedLineRow(line, index) {
  const row = el("div", `saved-line saved-line-${line.kind}`);
  row.dataset.index = String(index);
  row.append(
    textEl("span", "saved-line-no", line.old_line === null ? "" : String(line.old_line)),
    textEl("span", "saved-line-no", line.new_line === null ? "" : String(line.new_line)),
    textEl("span", "saved-line-sign", SIGNS[line.kind]),
    textEl("span", "saved-line-text", line.text),
  );
  return row;
}

/**
 * 行を `host` の後ろに足す。保存した行は数十万行になり得るので、引数に広げず 1 行ずつ足す
 * （広げると、引数の数の上限で RangeError になる）。
 * @param {HTMLElement} host
 * @param {SavedLine[]} lines
 */
function appendRows(host, lines, offset = 0) {
  const rows = document.createDocumentFragment();
  lines.forEach((line, index) => rows.appendChild(savedLineRow(line, offset + index)));
  host.appendChild(rows);
}

/** 出している保存した行に付けた、色付けした行ごとの HTML。 */
/** @type {WeakMap<Element, string[]>} */
const savedColors = new WeakMap();

/**
 * 色付けした行ごとの HTML を、出ている行の本文に入れる。null なら無地に戻す。
 * @param {HTMLElement} host `savedLinesView` が作った要素
 * @param {string[] | null} html
 */
export function showSavedLineColors(host, html) {
  if (html) savedColors.set(host, html);
  else savedColors.delete(host);
  for (const row of host.querySelectorAll(".saved-line")) {
    const text = row.querySelector(".saved-line-text");
    const colored = html?.[Number(/** @type {HTMLElement} */ (row).dataset.index)];
    if (!text) continue;
    if (typeof colored === "string") text.innerHTML = colored;
    else text.textContent = text.textContent;
  }
}

/**
 * 保存した行。fold なら 14 行を超えたとき途中を畳み、`Show N more lines` でその場で全部を出す。
 * keep に開いたことが残っていれば（会話パネルの描き直しの前に開いていた）、畳まずに出す。
 * 行は出した後に、`path` の言語で色付けする。
 * @param {SavedLine[]} lines
 * @param {boolean} fold
 * @param {string} path
 * @param {import('./parts.js').ReaderKeep} [keep]
 */
export function savedLinesView(lines, fold, path, keep) {
  const host = el("div", "saved-lines");
  /** @type {string | undefined} */
  let signed;
  const sign = () => (signed ??= JSON.stringify([path, lines]));
  const opened = fold && keep?.read(sign)?.kind === "excerpt";
  const { head, hidden, tail } = fold && !opened ? foldSavedLines(lines) : { head: lines, hidden: 0, tail: [] };
  appendRows(host, head);
  if (hidden > 0) {
    const more = button("saved-lines-more");
    const dots = textEl("span", "saved-lines-dots", "⋯");
    dots.setAttribute("aria-hidden", "true");
    more.append(dots, textEl("span", "", `Show ${hidden} more lines`));
    more.addEventListener("click", () => {
      const focused = document.activeElement === more;
      keep?.write(sign, { kind: "excerpt" });
      host.replaceChildren();
      appendRows(host, lines);
      showSavedLineColors(host, savedColors.get(host) ?? null);
      // 押したボタンは消えるので、フォーカスを body に落とさず、出した最初の行へ移す。
      const first = host.children[head.length];
      if (focused && first instanceof HTMLElement) {
        first.tabIndex = -1;
        first.focus();
      }
    });
    host.append(more);
  }
  appendRows(host, tail, lines.length - tail.length);
  void actions.colorSavedLines(path, lines, host);
  return host;
}

/** いまのコードと違うときに見出しの行に付ける印。コメントの outdated の印と同じ見た目。 */
export function outdatedMark() {
  const mark = textEl("span", "t-outdated-mark", "Outdated");
  mark.title = "The code changed after this was written. Showing the lines as they were then.";
  return mark;
}

/** 参照の行の状態を確かめ直す関数。抜粋と面のカードが自分を登録する。 */
/** @type {WeakMap<Element, () => void>} */
const checks = new WeakMap();

/**
 * 参照ごとの見出しの行（パス、Outdated、Open in Code）と保存した行。抜粋と、図の要素から開く面のカードが使う。
 * @param {LineReference} reference
 * @param {SavedLine[]} lines
 * @param {{className: string, fold: boolean, title?: string, comment?: (button: HTMLButtonElement) => void, keep?: import('./parts.js').ReaderKeep}} options
 */
export function lineReferenceView(reference, lines, options) {
  const host = el("section", options.className);
  const head = el("header", "line-reference-head");
  // 見出しとパスと印は残りの幅で折り返し、操作のボタンは見出しの行の右に残す。
  const where = el("span", "line-reference-where");
  if (options.title) {
    where.append(textEl("span", "line-reference-title", options.title));
  }
  const mark = outdatedMark();
  mark.hidden = true;
  where.append(textEl("code", "line-reference-path", lineLocation(reference)), mark);
  const open = button("btn line-reference-open");
  open.textContent = "Open in Code";
  open.setAttribute("aria-label", `Open in Code: ${lineLocation(reference)}`);
  open.addEventListener("click", () => actions.followExplanationReference(reference, open));
  head.append(where, open);
  if (options.comment) {
    const comment = options.comment;
    const control = button("part-diagram-tool part-diagram-comment");
    control.title = "Comment on this excerpt";
    control.setAttribute("aria-label", `Comment on ${options.title ?? lineLocation(reference)}`);
    const icon = svgIcon(COMMENT_ICON);
    icon.setAttribute("aria-hidden", "true");
    control.append(icon);
    control.addEventListener("click", () => comment(control));
    head.append(control);
  }
  const unavailable = textEl("p", "line-reference-unavailable", "");
  unavailable.setAttribute("role", "status");
  unavailable.hidden = true;
  host.append(head, unavailable, savedLinesView(lines, options.fold, reference.path, options.keep));
  let generation = 0;
  const check = () => {
    const current = ++generation;
    void actions.checkSavedLines(reference, lines).then((status) => {
      if (current !== generation) {
        return;
      }
      mark.hidden = !status.outdated;
      unavailable.hidden = status.reason === null;
      unavailable.textContent =
        status.reason === null ? "" : `Reference unavailable for this display version · ${status.reason}`;
      open.disabled = status.reason !== null;
      open.title = status.reason ?? "";
    });
  };
  host.dataset.lineReference = "";
  checks.set(host, check);
  check();
  return host;
}

/**
 * 抜粋のブロック。
 * @param {import('../content-types.js').Excerpt} part
 * @param {SavedLine[]} lines
 * @param {(button: HTMLButtonElement) => void} [comment] 説明のブロックの抜粋にだけ渡す
 * @param {import('./parts.js').ReaderKeep} [keep] 会話パネルの抜粋にだけ渡す
 */
export function excerptView(part, lines, comment, keep) {
  return lineReferenceView(part.reference, lines, {
    className: "part-excerpt",
    fold: true,
    title: part.title,
    comment,
    keep,
  });
}

/** コードの一覧を取り込み直した後、出ている抜粋と面のカードの印を確かめ直す。 */
export function recheckLineReferences() {
  for (const host of document.querySelectorAll("[data-line-reference]")) {
    checks.get(host)?.();
  }
}
