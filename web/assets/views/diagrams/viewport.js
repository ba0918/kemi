// shoryo固定公開版のviewport操作と実寸再検証をkemiのviewsへ接続。MIT: ../../diagrams/LICENSE
// @ts-check
import { button, closeButton, el, textEl, svgIcon, COMMENT_ICON } from '../../dom.js';
import { drawing, svgElement, textMetrics } from '../../diagrams/explanation-svg.js';
import { sequenceDrawing } from '../../diagrams/explanation-sequence.js';
import { flowDrawing } from '../../diagrams/explanation-flow.js';
import { validateDrawing } from '../../diagrams/explanation-layout-validation.js';
import { PanZoom } from '../../diagrams/pan-zoom.js';
import { referencedElements, withElementMarks } from '../../element-references.js';
import { colorMarks, linkElements } from './elements.js';

/**
 * 図の見出しの行の題。参照を持つ要素がある図は、題の後ろに `‹› opens code` の案内を添え、狭いときは題の下へ折り返す。
 * @param {import('../../content-types.js').ContentPart & {title: string, role: string}} part
 */
export function diagramTitle(part) {
  const metadata = textEl('header', 'part-metadata', `${part.title} · ${part.role}`);
  if (referencedElements(part).length === 0) return metadata;
  const title = el('div', 'part-diagram-title');
  const hint = el('span', 'part-diagram-hint');
  hint.append(textEl('span', 'diagram-mark', '‹›'), document.createTextNode(' opens code'));
  title.append(metadata, hint);
  return title;
}

/**
 * 図の見出しの行の右に置くコメントのボタン。説明のブロックの図にだけ置く。
 * @param {string} title @param {(button: HTMLButtonElement) => void} comment
 */
export function diagramCommentButton(title, comment) {
  const control = button('part-diagram-tool part-diagram-comment');
  control.title = 'Comment on this diagram'; control.setAttribute('aria-label', `Comment on ${title}`);
  const icon = svgIcon(COMMENT_ICON); icon.setAttribute('aria-hidden', 'true');
  control.append(icon);
  control.addEventListener('click', () => comment(control));
  return control;
}

/**
 * @typedef {{part: object, host: HTMLElement, svg: SVGSVGElement, enlarge: HTMLButtonElement, links: import('./elements.js').ElementLinks | undefined}} InlineDiagram
 */

/** インラインの図の要素から、その図。別表示を開いている間に図が描き直されたとき、いま画面にある同じ図を探すのに使う。 */
/** @type {WeakMap<Element, InlineDiagram>} */
const inlineDiagrams = new WeakMap();

/**
 * 別表示を開いたインラインの図。描き直されて画面から外れていれば、いま画面にある同じパーツの図。無ければ開いたときの図。
 * @param {InlineDiagram} opened
 * @returns {InlineDiagram}
 */
function currentInline(opened) {
  if (opened.host.isConnected) return opened;
  for (const host of document.querySelectorAll('section.part-diagram:not(.part-diagram-modal)')) {
    const found = inlineDiagrams.get(host);
    if (found && found.part === opened.part) return found;
  }
  return opened;
}

/**
 * @param {import('../../content-types.js').IdentifiedSequence|import('../../diagrams/types.js').Flow} part @param {boolean} [modal]
 * @param {{comment?: (button: HTMLButtonElement) => void, close?: () => void, links?: import('./elements.js').ElementLinks, keep?: import('../parts.js').ReaderKeep}} [options]
 * keep は会話パネルの描き直しでも残す拡大と移動の読み書き（会話パネルのインラインの図にだけ渡す）。close は別表示を閉じる処理（別表示でだけ渡す）。links は参照を持つ要素を押したときの受け手。別表示には、別表示を閉じてから
 * インラインの同じ要素を押したときと同じ面を開く受け手を渡す
 */
export function diagramViewport(part, modal = false, options = {}) {
  const host = el('section', modal ? 'part-diagram part-diagram-modal' : 'part-diagram');
  const head = el('div', 'part-diagram-head');
  head.append(diagramTitle(part));
  const marked = withElementMarks(part);
  const surface = el('div', 'part-diagram-surface');
  surface.tabIndex = 0; surface.setAttribute('role', 'group'); surface.setAttribute('aria-label', `${part.title} diagram controls`);
  const controls = el('div', 'part-diagram-controls');
  controls.setAttribute('role','group'); controls.setAttribute('aria-label',`${part.title} view tools`);
  // 描画に失敗した図には拡大の操作を出さない。コメントのボタンは失敗した図にも残す。
  const viewTools = el('div', 'part-diagram-view-tools');
  controls.append(viewTools);
  head.append(controls);
  const svg = svgElement('svg', { class: 'explanation-diagram', role: 'img', 'aria-label': part.title });
  /** @type {string | undefined} */ let signed;
  const sign = () => (signed ??= JSON.stringify(part));
  // 描き直す前の同じ図の拡大と移動が残っていれば、そこから始める。
  const kept = options.keep?.read(sign) ?? null;
  const start = kept?.kind === 'diagram' ? kept : null;
  let ready = false, fitted = start?.fitted ?? false, signature = '', queued = false;
  const remember = () => options.keep?.write(sign, { kind: 'diagram', view: { ...zoom.view }, fitted });
  const zoom = new PanZoom(surface, start?.view ?? { x: 0, y: 0, k: 1 }, view => {
    fitted = false; svg.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.k})`; remember();
  }, modal ? 'canvas' : 'inline');
  const whole = () => {
    if (!ready) return;
    const box = surface.getBoundingClientRect(), width = Number(svg.getAttribute('width')), height = Number(svg.getAttribute('height'));
    if (box.width <= 0 || box.height <= 0) return;
    const k = Math.min(1, (box.width - 24) / width, (box.height - 24) / height);
    zoom.set({ k, x: (box.width - width * k) / 2, y: (box.height - height * k) / 2 }); fitted = true; remember();
  };
  const zoomTools = el('div','part-diagram-tool-group'), panTools = el('div','part-diagram-tool-group');
  zoomTools.setAttribute('role','group'); zoomTools.setAttribute('aria-label','Zoom and framing');
  panTools.setAttribute('role','group'); panTools.setAttribute('aria-label','Pan');
  viewTools.append(zoomTools);
  // インラインではパンはドラッグと矢印キーで行う。パンのボタンとリセットは別表示にだけ置く。
  if (modal) viewTools.append(panTools);
  /** @param {string} label @param {string} icon @param {()=>void} action @param {HTMLElement} [group] */
  const control = (label, icon, action, group = zoomTools) => {
    const btn = button('part-diagram-tool'); btn.title = label; btn.setAttribute('aria-label',label);
    const glyph = textEl('span','part-diagram-glyph',icon); glyph.setAttribute('aria-hidden','true');
    btn.append(glyph,textEl('span','part-diagram-control-label',label));
    btn.addEventListener('click', action); group.append(btn); return btn;
  };
  control('Zoom out', '−', () => zoom.zoomBy(1 / 1.2)); control('Zoom in', '+', () => zoom.zoomBy(1.2));
  control('Show whole diagram', 'Fit', whole).classList.add('part-diagram-tool-text');
  /** @type {Record<string,[number,number]>} */ const moves = { ArrowLeft: [-40, 0], ArrowRight: [40, 0], ArrowUp: [0, -40], ArrowDown: [0, 40] };
  if (modal) {
    control('Reset diagram', '↺', () => { fitted = false; zoom.set({ x: 0, y: 0, k: 1 }); });
    const arrows = ['←','→','↑','↓'];
    for (const [index, [key, [dx, dy]]] of Object.entries(moves).entries()) control(`Move ${key.slice(5).toLowerCase()}`, arrows[index], () => zoom.set({ ...zoom.view, x: zoom.view.x + dx, y: zoom.view.y + dy }),panTools);
    // 閉じる操作は、ダイアログの慣例どおり右上の × にする。見出しの行の右端に置き、ほかの操作とは区切る。
    // 操作の並びの外に置くのは、狭い画面で操作を題の下へ回しても × だけは題の行に残すため。
    if (options.close) {
      const closeTools = el('div','part-diagram-tool-group part-diagram-close-group');
      head.append(closeTools);
      const close = closeButton('Close diagram'); close.addEventListener('click', options.close); closeTools.append(close);
    }
  }
  if (!modal) {
    const enlarge = control('Open diagram separately', '⤢', () => {
      const dialog = document.createElement('dialog'); dialog.className = 'part-diagram-dialog';
      dialog.setAttribute('aria-label', part.title);
      dialog.addEventListener('keydown', event => event.stopPropagation());
      // 開いている間に会話パネルの描き直しで図が作り直されていれば、閉じた後は画面にある同じ図へ戻る。
      const finish = () => {
        const shown = currentInline(self);
        dialog.close(); dialog.remove(); shown.enlarge.focus(); shown.host.scrollIntoView({ block: 'nearest' });
      };
      dialog.addEventListener('cancel', event => { event.preventDefault(); finish(); });
      // 暗くした背景を押しても閉じる。背景を押すと dialog 自身に届くので、箱の外かを位置で見分ける（箱の余白も dialog に届く）。
      dialog.addEventListener('click', event => {
        const box = dialog.getBoundingClientRect();
        if (event.target === dialog && (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom)) finish();
      });
      // 面は別表示の上には出さない。別表示を閉じ、インラインの同じ要素から開く（読み位置、フォーカス、Prev / Next は
      // インラインの図を基準にする）。インラインの要素が描き直しの途中で見つからなければ、図のまとまりを基準にする。
      const pressed = options.links && {
        part: options.links.part,
        open: (/** @type {string} */ id) => {
          const shown = currentInline(self);
          finish();
          (shown.links ?? options.links)?.open(id, shown.svg.querySelector(`[data-element-id="${CSS.escape(id)}"]`) ?? shown.host);
        },
      };
      const view = diagramViewport(part, true, { close: finish, links: pressed || undefined });
      dialog.append(view); document.body.append(dialog); dialog.showModal();
      /** @type {HTMLButtonElement|null} */ (view.querySelector('button[aria-label="Close diagram"]'))?.focus();
    });
    /** @type {InlineDiagram} */
    const self = { part, host, svg, enlarge, links: options.links };
    inlineDiagrams.set(host, self);
    if (options.comment) controls.append(diagramCommentButton(part.title, options.comment));
  }
  surface.addEventListener('keydown', event => {
    if (event.target !== surface || event.ctrlKey || event.metaKey || event.altKey || !ready) return;
    const move = moves[event.key];
    if (move) { event.preventDefault(); event.stopPropagation(); zoom.set({ ...zoom.view, x: zoom.view.x + move[0], y: zoom.view.y + move[1] }); }
    else if (event.key === '+' || event.key === '-') { event.preventDefault(); event.stopPropagation(); zoom.zoomBy(event.key === '+' ? 1.2 : 1 / 1.2); }
    else if (event.key === '0') { event.preventDefault(); event.stopPropagation(); whole(); }
  });
  function conditions() {
    const probe = svgElement('text');
    const sample = svg.isConnected ? svg : svgElement('svg', { class: 'explanation-diagram' });
    if (sample !== svg) surface.append(sample); sample.append(probe);
    const styles = [sample, ...sample.querySelectorAll('text')].map(node => {
      const style = getComputedStyle(node); return [style.fontFamily, style.fontSize, style.fontWeight, style.fontStyle, style.letterSpacing, style.wordSpacing, style.lineHeight].join('|');
    });
    probe.remove(); if (sample !== svg) sample.remove();
    const zooms = [];
    for (let node = surface.parentElement; node; node = node.parentElement) zooms.push(getComputedStyle(node).zoom);
    return [surface.getClientRects().length > 0, ...new Set(styles), ...zooms, window.devicePixelRatio, window.visualViewport?.scale].join('|');
  }
  async function render() {
    await document.fonts.ready;
    if (!host.isConnected) return;
    surface.replaceChildren(svg); svg.replaceChildren();
    svg.style.transform = '';
    try {
      const draw = drawing(svg, textMetrics(svg));
      const result = marked.type === 'flow' ? flowDrawing(marked, draw, key => key.endsWith('start') ? 'Start' : 'End') : sequenceDrawing(marked, draw);
      validateDrawing(result);
      if (options.links) linkElements(svg, options.links);
      else colorMarks(svg, part);
      ready = true; surface.classList.remove('failed'); viewTools.hidden = false;
      surface.style.height = modal ? '65vh' : `min(${result.height}px, 22.5rem, 50vh)`;
      svg.style.transform = `translate(${zoom.view.x}px, ${zoom.view.y}px) scale(${zoom.view.k})`;
      if (fitted || modal) whole();
    } catch (error) {
      ready = false; viewTools.hidden = true; surface.classList.add('failed'); surface.style.height = '';
      zoom.cancelGesture();
      const status = textEl('p', 'part-failure', `Diagram unavailable: ${error}`); status.setAttribute('role', 'status');
      surface.replaceChildren(status, textEl('pre', 'part-original', JSON.stringify(part, null, 2)));
    }
    signature = conditions();
  }
  function schedule() { if (queued) return; queued = true; requestAnimationFrame(() => { queued = false; void render(); }); }
  const resize = new ResizeObserver(() => { if (signature !== conditions()) schedule(); if (fitted) whole(); });
  const observer = new MutationObserver(records => {
    if (!host.isConnected) { observer.disconnect(); resize.disconnect(); document.fonts.removeEventListener('loadingdone', schedule); window.removeEventListener('resize', schedule); zoom.destroy(); return; }
    // 文字の大きさ・書体・zoom・見えるかどうかを変えうるのは、図の祖先（と面そのもの）の属性と head の中身だけ。
    // ほかの要素の属性（Code の見方のスクロールで毎フレーム変わる行の style など）では条件を読み直さない。
    if (records.some(record => (record.type === 'attributes' && !(record.target instanceof SVGElement) && record.target.contains(surface)) || document.head.contains(record.target)) && signature !== conditions()) schedule();
  });
  requestAnimationFrame(() => {
    if (!host.isConnected) return;
    resize.observe(surface); observer.observe(document.documentElement, { attributes: true });
    observer.observe(document.head, { childList: true, subtree: true, characterData: true, attributes: true });
    observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'hidden', 'style'] });
    document.fonts.addEventListener('loadingdone', schedule); window.addEventListener('resize', schedule); void render();
  });
  host.append(head, surface); viewTools.hidden = true; return host;
}
