// shoryo固定公開版 diagram.js/measure.js のgrid配置・三行省略・全文操作を限定取り込み。MIT: ../../diagrams/LICENSE
// @ts-check
import { el, textEl } from '../../dom.js';
import { svgElement, textMetrics } from '../../diagrams/explanation-svg.js';
import { labelBesideSegment } from '../../diagrams/explanation-collision.js';
import { diagramCommentButton, diagramTitle } from './viewport.js';
import { elementMark, referencesOf } from '../../element-references.js';
import { linkGridNode } from './elements.js';

/**
 * grid 図は非対話の表示。説明のブロックでは見出しの行の右にコメントのボタンだけを置く。
 * 参照を持つ node は、ラベルの後ろに印を付け、押すとコードの面を開く（全文の開閉はしない）。
 * @param {{type:'diagram',title:string,role:string,source:string,element_references?:import('../../content-types.js').ElementReferences}} part
 * @param {{comment?: (button: HTMLButtonElement) => void, links?: import('./elements.js').ElementLinks}} [options]
 */
export function gridView(part, options = {}) {
  const host = el('section', 'part-grid');
  const head = el('div', 'part-diagram-head');
  head.append(diagramTitle(part));
  if (options.comment) {
    const controls = el('div', 'part-diagram-controls');
    controls.setAttribute('role', 'group'); controls.setAttribute('aria-label', `${part.title} view tools`);
    controls.append(diagramCommentButton(part.title, options.comment));
    head.append(controls);
  }
  host.append(head);
  requestAnimationFrame(async () => {
    await document.fonts.ready;
    if (!host.isConnected) return;
    const svg = svgElement('svg', { class: 'diagram', role: 'img', 'aria-label': part.title });
    host.append(svg);
    try {
      const metrics = textMetrics(svg);
      /** @type {Map<string,{label:string,slot:boolean}>} */ const nodes = new Map();
      /** @type {string[][]} */ const rows = [];
      /** @type {{from:string,to:string,label:string}[]} */ const edges = [];
      for (const raw of part.source.split('\n')) {
        const line = raw.trim(); if (!line) continue;
        if (line.startsWith('|')) { rows.push(line.replace(/^\|/, '').replace(/\|$/, '').split('|').map(cell => cell.trim())); continue; }
        const edge = line.match(/^(\S+)\s*->\s*(\S+?)\s*(?::\s*(.*))?$/);
        if (edge) { edges.push({ from: edge[1], to: edge[2], label: edge[3] ?? '' }); continue; }
        const node = line.match(/^(\S+)\s*=\s*(\?)?\s*(.*)$/);
        if (node) nodes.set(node[1], { label: node[3], slot: node[2] === '?' });
      }
      /** @type {Map<string,{x:number,y:number}>} */ const at = new Map();
      rows.forEach((row, y) => row.forEach((id, x) => { if (id !== '.' && id && !at.has(id)) at.set(id, { x, y }); }));
      let extra = 0; for (const id of nodes.keys()) if (!at.has(id)) at.set(id, { x: extra++, y: rows.length });
      const prepared = [...at].map(([id, point]) => {
        const node = nodes.get(id); if (!node) throw new Error('Unknown grid node');
        const whole = metrics.wrap(node.label, 134).lines;
        const cut = whole.slice(0, 3);
        if (whole.length > 3) {
          let tail = cut[2]; while (tail && metrics.width(`${tail}…`) > 134) tail = [...tail].slice(0, -1).join(''); cut[2] = `${tail}…`;
        }
        const count = referencesOf(part, id).length;
        const mark = count > 0 ? elementMark(count) : null;
        let shortened = whole.length > cut.length;
        if (mark) {
          // 印は最後の行の後ろに置く。収まらなければ、その行を省略して印の場所を空ける。
          const last = cut.length - 1;
          let tail = cut[last];
          if (metrics.width(`${tail} ${mark}`) > 134) {
            tail = tail.replace(/…$/u, '');
            while (tail && metrics.width(`${tail}… ${mark}`) > 134) tail = [...tail].slice(0, -1).join('');
            cut[last] = `${tail}…`; shortened = true;
          }
        }
        return { id, point, node, cut, whole, mark, shortened };
      });
      const edgeLabelWidths = edges.map(edge => metrics.width(edge.label));
      metrics.dispose();
      /** @type {Map<number,number>} */ const heights = new Map();
      for (const node of prepared) heights.set(node.point.y, Math.max(heights.get(node.point.y) ?? 0, node.cut.length * 15 + 20, 44));
      const content = svgElement('g', { transform: 'translate(16 16)' }); svg.append(content);
      /** @param {string[]} lines @param {number} x @param {number} y @param {string|null} [mark] 最後の行の後ろに付ける印 */
      const label = (lines, x, y, mark = null) => {
        const spans = lines.map((line, i) => svgElement('tspan', { x, dy: i === 0 ? 0 : 15 }, line));
        if (mark) { spans[spans.length - 1].append(' ', svgElement('tspan', { class: 'diagram-mark' }, mark)); }
        return svgElement('text', { x, y: y - (lines.length - 1) * 7.5, 'text-anchor': 'middle', 'dominant-baseline': 'middle' }, spans);
      };
      /** @param {{x:number,y:number}} point */ const center = point => ({ x: point.x * 250 + 125, y: point.y * 130 + 65 });
      for (const [i, edge] of edges.entries()) {
        const from = at.get(edge.from), to = at.get(edge.to); if (!from || !to || edge.from === edge.to) continue;
        const a = center(from), b = center(to), length = Math.hypot(b.x - a.x, b.y - a.y), dx = (b.x - a.x) / length, dy = (b.y - a.y) / length;
        const offset = edges.some(e => e.from === edge.to && e.to === edge.from) ? 8 : 0;
        /** @param {{x:number,y:number}} p @param {number} height @param {number} vx @param {number} vy */
        const border = (p, height, vx, vy) => { const t = Math.min(vx === 0 ? Infinity : 78 / Math.abs(vx), vy === 0 ? Infinity : (height / 2 + 3) / Math.abs(vy)); return { x: p.x + vx * t - dy * offset, y: p.y + vy * t + dx * offset }; };
        const start = border(a, heights.get(from.y) ?? 44, dx, dy), end = border(b, heights.get(to.y) ?? 44, -dx, -dy);
        content.append(svgElement('line', { x1: start.x, y1: start.y, x2: end.x, y2: end.y }));
        content.append(svgElement('polygon', { points: `${end.x},${end.y} ${end.x - dx * 8 + dy * 3},${end.y - dy * 8 - dx * 3} ${end.x - dx * 8 - dy * 3},${end.y - dy * 8 + dx * 3}` }));
        if (edge.label) { const centre = labelBesideSegment(start, end, { width: edgeLabelWidths[i], height: 15 }, 4); content.append(label([edge.label], centre.x, centre.y)); }
      }
      const frame = () => {
        const box = content.getBBox(); const width = box.width + 32, height = box.height + 32;
        svg.setAttribute('viewBox', `${box.x} ${box.y} ${width} ${height}`); svg.setAttribute('width', String(width)); svg.setAttribute('height', String(height));
      };
      for (const { id, point, node, cut, whole, mark, shortened } of prepared) {
        const c = center(point), height = heights.get(point.y) ?? 44;
        const rect = svgElement('rect', { x: c.x - 75, y: c.y - height / 2, width: 150, height, rx: 6, ...(node.slot ? { 'stroke-dasharray': '6 4' } : {}) });
        const group = svgElement('g', {}, rect, label(cut, c.x, c.y, mark)); content.append(group);
        if (mark && options.links) {
          if (shortened) group.prepend(svgElement('title', {}, node.label));
          linkGridNode(/** @type {SVGGElement} */ (group), id, node.label, options.links);
          svg.setAttribute('role', 'group');
        } else if (whole.length > cut.length) {
          const tip = svgElement('title', {}, node.label);
          group.prepend(tip);
          group.setAttribute('tabindex', '0'); group.setAttribute('role', 'button'); group.setAttribute('aria-label', node.label); group.setAttribute('aria-expanded', 'false');
          // img の子は支援技術に届かない。押せる node を持つ図は、参照を持つときと同じく名前付きのまとまりにする。
          svg.setAttribute('role', 'group');
          let showing = false;
          const toggle = () => {
            showing = !showing; group.setAttribute('aria-expanded', String(showing)); const grown = showing ? Math.max(44, whole.length * 15 + 20) : height;
            rect.setAttribute('y', String(c.y - grown / 2)); rect.setAttribute('height', String(grown)); group.replaceChildren(tip, rect, label(showing ? whole : cut, c.x, c.y)); frame();
          };
          group.addEventListener('click', toggle); group.addEventListener('keydown', event => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); toggle(); } });
        }
      }
      frame();
    } catch (error) {
      svg.remove(); host.append(textEl('p', 'part-failure', `Diagram unavailable: ${error}`), textEl('pre', 'part-original', JSON.stringify(part, null, 2)));
    }
  });
  return host;
}
