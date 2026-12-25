// @ts-check
// 参照を持つ図の要素を押せるようにする（R-EXPLANATION-CODE-PANEL）。diagrams/ が描いた SVG を、描き終えた後に
// 要素ごとの <g> にまとめる。図の描き方は変えない。sequence の message は描いた順（events の順）で対応を取る。
import { state } from '../../state.js';
import { svgElement } from '../../diagrams/explanation-svg.js';
import { MARK_JOINER, keepMarkWhole, referencedElements, sequenceMessages } from '../../element-references.js';

/** @typedef {import('../../content-types.js').ContentPart} ContentPart */

/**
 * 図の要素を押したときの受け手。part は印を足す前のパーツ（要素の ID と参照の持ち主）。
 * @typedef {{part: ContentPart, open: (id: string, origin: Element) => void}} ElementLinks
 */

/** 押せる要素の <g> から、その要素のパーツと ID と開く処理。 */
/** @type {WeakMap<Element, {part: ContentPart, id: string, open: (id: string, origin: Element) => void}>} */
const linked = new WeakMap();

/** 押す操作を受け取るようにした図の面。 */
/** @type {WeakSet<Element>} */
const wired = new WeakSet();

/** ドラッグと取り違えない、押してから離すまでの動きの上限（px）。図を動かす操作が動き出す距離と同じ。 */
const CLICK_SLOP = 4;

/**
 * 図の面で、要素の上で押して動かさずに離したら開く。図を動かす操作は動き出すとポインタを面に捕まえ、
 * タッチでは押した時点で捕まえる。そのとき click は要素ではなく面に届くので、押した要素は pointerdown で覚える。
 * @param {Element} surface
 */
function wirePresses(surface) {
  if (wired.has(surface)) return;
  wired.add(surface);
  /** @type {{g: Element, x: number, y: number} | null} */
  let pressed = null;
  surface.addEventListener('pointerdown', (event) => {
    const pointer = /** @type {PointerEvent} */ (event);
    const target = /** @type {Element} */ (event.target);
    const g = target.closest?.('.diagram-link') ?? null;
    pressed = g && pointer.button === 0 ? { g, x: pointer.clientX, y: pointer.clientY } : null;
  }, true);
  surface.addEventListener('click', (event) => {
    const press = pressed;
    pressed = null;
    const pointer = /** @type {MouseEvent} */ (event);
    if (!press || !press.g.isConnected || Math.hypot(pointer.clientX - press.x, pointer.clientY - press.y) >= CLICK_SLOP) return;
    const owner = linked.get(press.g);
    owner?.open(owner.id, press.g);
  });
}

const MARK = new RegExp(`(\\s|${MARK_JOINER})?(‹›[²³⁴⁵⁶⁷⁸]?)$`, 'u');

/**
 * ラベルの最後の行の印を、色を変える <tspan> に分ける。折り返しで切れた印は先に最後の行へ寄せる。
 * 印の前の単語つなぎは空白に戻す。
 * 印が行の頭にあっても（前に空白が無くても）分ける。
 * @param {Element} text
 */
function styleMark(text) {
  const spans = Array.from(text.children);
  const whole = keepMarkWhole(spans.map((span) => span.textContent ?? ''));
  spans.forEach((span, i) => { if (span.textContent !== whole[i]) span.textContent = whole[i]; });
  const last = text.lastElementChild ?? text;
  const content = last.textContent ?? '';
  const found = content.match(MARK);
  if (!found) return;
  const gap = found[1] === MARK_JOINER ? ' ' : (found[1] ?? '');
  last.textContent = content.slice(0, content.length - found[0].length) + gap;
  last.append(svgElement('tspan', { class: 'diagram-mark' }, found[2]));
}

/**
 * @param {Element[]} nodes 同じ要素を描いた要素（文書の順）
 * @param {string} id
 * @param {string} label
 * @param {ElementLinks} links
 */
function group(nodes, id, label, links) {
  const first = nodes[0];
  const g = svgElement('g', { class: 'diagram-link', role: 'button', tabindex: 0, 'aria-label': `${label} · open code`, 'data-element-id': id });
  first.before(g);
  g.append(...nodes);
  const box = g.getBBox();
  g.prepend(svgElement('rect', { class: 'diagram-link-hit', x: box.x - 6, y: box.y - 4, width: box.width + 12, height: box.height + 8, rx: 6 }));
  g.addEventListener('keydown', (event) => {
    const key = /** @type {KeyboardEvent} */ (event).key;
    if (key === 'Enter' || key === ' ') {
      event.preventDefault();
      event.stopPropagation();
      links.open(id, g);
    }
  });
  linked.set(g, { part: links.part, id, open: links.open });
  g.classList.toggle('current', isCurrent(links.part, id));
}

/** @param {ContentPart} part @param {string} id */
function isCurrent(part, id) {
  return state.codePanel.open && state.codePanel.part === part && state.codePanel.element === id;
}

/**
 * 描き終えた sequence・flow の SVG で、参照を持つ要素を描いた要素（文書の順）と、印の付いたラベル。
 * @param {SVGSVGElement} svg
 * @param {ContentPart} part
 * @returns {{id: string, label: string, nodes: Element[], text: Element}[]}
 */
function referencedDrawing(svg, part) {
  const elements = new Map(referencedElements(part).map((element) => [element.id, element.label]));
  /** @type {{id: string, label: string, nodes: Element[], text: Element}[]} */
  const found = [];
  if (part.type === 'sequence') {
    const labels = Array.from(svg.querySelectorAll('text[data-message-label]'));
    sequenceMessages(part).forEach((message, index) => {
      const label = message.id === undefined ? undefined : elements.get(message.id);
      const text = labels[index];
      if (label === undefined || !text || message.id === undefined) return;
      const path = text.nextElementSibling;
      const head = path?.nextElementSibling;
      const nodes = [text];
      if (path?.matches('path[data-message]')) nodes.push(path);
      if (head?.matches('polygon.explanation-arrowhead')) nodes.push(head);
      found.push({ id: message.id, label, nodes, text });
    });
  } else if (part.type === 'flow') {
    for (const [id, label] of elements) {
      const escaped = CSS.escape(id);
      const nodes = Array.from(svg.querySelectorAll(`[data-node="${escaped}"], [data-terminal-marker="${escaped}"], [data-node-label="${escaped}"]`));
      const text = svg.querySelector(`[data-node-label="${escaped}"]`);
      if (nodes.length > 0 && text) found.push({ id, label, nodes, text });
    }
  }
  return found;
}

/**
 * 印の色だけを付ける（押したときの受け手を渡されていない図。要素は押せない）。
 * @param {SVGSVGElement} svg
 * @param {ContentPart} part
 */
export function colorMarks(svg, part) {
  for (const { text } of referencedDrawing(svg, part)) styleMark(text);
}

/**
 * 描き終えた sequence・flow の SVG の、参照を持つ要素を押せるようにする。描き直すたびに呼ぶ。
 * @param {SVGSVGElement} svg
 * @param {ElementLinks} links
 */
export function linkElements(svg, links) {
  const found = referencedDrawing(svg, links.part);
  if (found.length === 0) return;
  if (svg.parentElement) wirePresses(svg.parentElement);
  // 子を押せるよう、画像ひとつとしてではなく要素のまとまりとして読ませる。
  svg.setAttribute('role', 'group');
  for (const { id, label, nodes, text } of found) {
    styleMark(text);
    group(nodes, id, label, links);
  }
}

/**
 * grid の node のまとまりを押せるようにする（grid の view が描くときに呼ぶ）。
 * @param {SVGGElement} g
 * @param {string} id
 * @param {string} label 全文
 * @param {ElementLinks} links
 */
export function linkGridNode(g, id, label, links) {
  g.classList.add('diagram-link');
  g.setAttribute('role', 'button');
  g.setAttribute('tabindex', '0');
  g.setAttribute('aria-label', `${label} · open code`);
  g.setAttribute('data-element-id', id);
  g.addEventListener('click', () => links.open(id, g));
  g.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      links.open(id, g);
    }
  });
  linked.set(g, { part: links.part, id, open: links.open });
  g.classList.toggle('current', isCurrent(links.part, id));
}

/** 面に出している要素に印を付け、ほかの要素から外す。 */
export function markCurrentElement() {
  for (const g of document.querySelectorAll('.diagram-link')) {
    const owner = linked.get(g);
    g.classList.toggle('current', owner !== undefined && isCurrent(owner.part, owner.id));
  }
}

/**
 * パーツ part の要素 id を描いた、押せる要素。描き直された図でも、いま画面にある要素を返す。無ければ null。
 * @param {ContentPart} part
 * @param {string} id
 * @returns {Element | null}
 */
export function findElementLink(part, id) {
  for (const g of document.querySelectorAll(`.diagram-link[data-element-id="${CSS.escape(id)}"]`)) {
    if (linked.get(g)?.part === part) return g;
  }
  return null;
}
