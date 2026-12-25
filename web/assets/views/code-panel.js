// @ts-check
// 図の要素から開くコードの面と、右の列のタブ（R-EXPLANATION-CODE-PANEL）。面と会話パネルは同じ列を交代で使う。
import { dom } from "../dom.js";
import { codePanelShown, state } from "../state.js";
import { elementStep, referencedElements } from "../element-references.js";
import { lineReferenceView } from "./excerpt.js";
import { markCurrentElement } from "./diagrams/elements.js";

/** 面に描いてある要素。同じ要素のままなら、カードを作り直さない（行の確かめをやり直さない）。 */
/** @type {{part: unknown, element: string|null, lines: unknown}} */
let drawn = { part: null, element: null, lines: null };

/** 右の列の状態（どちらを出しているか、タブ、幅）を合わせる。会話パネルを描くたびにも呼ぶ。 */
export function renderColumn() {
  const panel = state.codePanel;
  const shown = codePanelShown();
  if (panel.open) {
    dom.conversation.dataset.code = shown ? "code" : "conversation";
  } else {
    delete dom.conversation.dataset.code;
  }
  dom.layout.style.setProperty("--cp-width", `${panel.width}px`);
  dom.railCode.hidden = !panel.open;
  dom.railCode.setAttribute("aria-pressed", String(shown));
  if (panel.open) {
    dom.cvRail.setAttribute("aria-pressed", String(!shown));
  } else {
    dom.cvRail.removeAttribute("aria-pressed");
  }
  dom.codePanel.hidden = !shown;
  dom.cpResizer.setAttribute("aria-valuenow", String(Math.round(panel.width)));
  markCurrentElement();
}

/** 面の中身を、いま出している要素に合わせる。 */
export function renderCodePanel() {
  renderColumn();
  const panel = state.codePanel;
  const part = panel.part;
  const id = panel.element;
  if (!panel.open || !part || id === null) {
    drawn = { part: null, element: null, lines: null };
    dom.cpCards.replaceChildren();
    return;
  }
  if (drawn.part === part && drawn.element === id && drawn.lines === panel.lines) {
    return;
  }
  drawn = { part, element: id, lines: panel.lines };
  const order = referencedElements(part);
  const step = elementStep(order, id);
  const title = "title" in part ? part.title : "";
  dom.cpFrom.textContent = `${part.type.toUpperCase()} · ${title}`;
  dom.cpName.textContent = order[step.position - 1]?.label ?? id;
  dom.cpPos.textContent = `${step.position} / ${step.total}`;
  dom.cpPrev.disabled = step.previous === null;
  dom.cpNext.disabled = step.next === null;
  const references = /** @type {import('../content-types.js').WithElementReferences} */ (part).element_references?.[id] ?? [];
  const saved = panel.lines?.elements?.[id] ?? [];
  dom.cpCards.replaceChildren(
    ...references.map((reference, index) =>
      lineReferenceView(reference, saved[index] ?? [], { className: "cp-card", fold: false }),
    ),
  );
  dom.cpCards.scrollTop = 0;
}
