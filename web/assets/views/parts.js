// @ts-check
import { actions } from "../actions.js";
import { COPY_ICON, copyText, el, iconButton, textEl } from "../dom.js";
import { diagramViewport } from "./diagrams/viewport.js";
import { gridView } from "./diagrams/grid.js";
import { excerptView } from "./excerpt.js";

/**
 * 描き直しても残す読み手の状態の読み書き。`sign` はパーツの中身の印で、中身が変わったパーツには残した状態を戻さない。
 * @typedef {{read: (sign: () => string) => import('../conversation-model.js').ReaderValue | null, write: (sign: () => string, value: import('../conversation-model.js').ReaderValue | null) => void}} ReaderKeep
 */

/**
 * 返信・発言の本文。lines は parts の位置（文字列の添字）から、その抜粋の保存した行への表。
 * keepAt はパーツの位置から、そのパーツの読み手の状態の読み書き。
 * @param {string | {body: string|null, parts?: import('../content-types.js').ContentPart[]|null, lines?: Record<string, import('../content-types.js').PartLines>|null}} content
 * @param {(index: number) => ReaderKeep} [keepAt]
 */
export function contentView(content, keepAt) {
  if (typeof content === "string" || !content.parts) {
    const body = typeof content === "string" ? content : (content.body ?? "");
    return partView({ type: "text", body });
  }
  const host = el("div", "content-parts");
  for (const [index, part] of content.parts.entries()) {
    host.append(partView(part, { lines: content.lines?.[String(index)], keep: keepAt?.(index) }));
  }
  return host;
}

/**
 * @typedef {{onMarkdown?: (host: HTMLElement) => void, onBlockComment?: (button: HTMLButtonElement) => void, lines?: import('../content-types.js').PartLines, keep?: ReaderKeep}} PartHooks
 * onMarkdown は Markdown の描画が終わった（失敗の表示を含む）後に呼ぶ。描画はサーバで行うので、
 * 見出しや選択の印はこの後でないと付けられない。onBlockComment を渡した図と抜粋にだけコメントのボタンを置く。
 * lines はそのパーツの保存した行（抜粋の行と、図の要素の参照の行）。keep は会話パネルで描き直しても残す読み手の状態。
 */

/**
 * @param {import('../content-types.js').ContentPart} value
 * @param {PartHooks} [hooks]
 */
export function partView(value, hooks = {}) {
  const host = el("section", "content-part");
  if (value.type === "text") {
    const body = value.body;
    host.append(textEl("pre", "part-original", body));
    void actions.renderPartMarkdown(body, host).then(() => hooks.onMarkdown?.(host));
  } else if (value.type === "code") {
    const body = value.body;
    const title = value.title ?? "";
    const language = value.language === "pseudocode" ? "Pseudocode" : value.language;
    const role = value.role;
    host.append(textEl("header", "part-metadata", `${title} ${language} · ${role}`));
    const frame = el("div", "part-code-frame");
    const pre = el("pre", "part-code");
    pre.append(textEl("code", "", body));
    frame.append(pre, copyCodeButton(body));
    host.append(frame);
  } else if (value.type === "excerpt") {
    host.append(excerptView(value, hooks.lines?.excerpt ?? [], hooks.onBlockComment, hooks.keep));
  } else if (value.type === "sequence" || value.type === "flow") {
    host.append(diagramViewport(value, false, { comment: hooks.onBlockComment, links: elementLinks(value, hooks), keep: hooks.keep }));
  } else if (value.type === "diagram") {
    host.append(gridView(value, { comment: hooks.onBlockComment, links: elementLinks(value, hooks) }));
  } else {
    host.append(textEl("pre", "part-original", JSON.stringify(value, null, 2)));
  }
  return host;
}

/**
 * 図の要素を押したときに、その要素のコードを面に出す受け手。
 * @param {import('../content-types.js').ContentPart} part
 * @param {PartHooks} hooks
 * @returns {import('./diagrams/elements.js').ElementLinks}
 */
function elementLinks(part, hooks) {
  return { part, open: (id, origin) => actions.openElementCode(part, hooks.lines ?? null, id, origin) };
}

/** @param {string} body */
function copyCodeButton(body) {
  const copy = iconButton("Copy code", COPY_ICON);
  copy.classList.add("part-copy");
  // コピーのラベルは、Explanation の選択・引用する本文には含めない。
  copy.setAttribute("data-explanation-injected", "");
  copy.addEventListener("click", async () => {
    const failure = await copyText(body);
    if (failure === null) {
      labelCopy(copy, "Copied", true);
    } else {
      labelCopy(copy, `Could not copy: ${failure}`, false);
    }
  });
  return copy;
}

/**
 * @param {HTMLButtonElement} copy
 * @param {string} label
 * @param {boolean} copied
 */
function labelCopy(copy, label, copied) {
  copy.title = label;
  copy.setAttribute("aria-label", label);
  copy.classList.toggle("copied", copied);
  window.setTimeout(() => {
    copy.title = "Copy code";
    copy.setAttribute("aria-label", "Copy code");
    copy.classList.remove("copied");
  }, 1_500);
}

/**
 * @param {HTMLElement} host
 * @param {string} html
 */
export function showMarkdown(host, html) {
  const rendered = el("div", "part-markdown");
  rendered.innerHTML = html;
  for (const code of rendered.querySelectorAll("pre > code")) {
    const pre = code.parentElement;
    if (!pre) {
      continue;
    }
    const frame = el("div", "part-code-frame");
    pre.classList.add("part-code");
    pre.replaceWith(frame);
    frame.append(pre, copyCodeButton(code.textContent ?? ""));
  }
  host.replaceChildren(rendered);
}

/**
 * @param {HTMLElement} host
 * @param {string} body
 * @param {unknown} reason
 */
export function markdownFailure(host, body, reason) {
  const status = textEl("p", "part-failure", `Markdown unavailable: ${reason}`);
  status.setAttribute("role", "status");
  host.replaceChildren(status, textEl("pre", "part-original", body));
}
