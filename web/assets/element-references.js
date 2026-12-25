// @ts-check
// 図の要素の参照（R-EXPLANATION-ELEMENT、R-EXPLANATION-CODE-PANEL）。参照を持つ要素の印と、
// コードの面の Prev / Next の順。図の描き方（diagrams/）は変えず、描く前のパーツと描いた後の要素の対応だけを持つ。

/** @typedef {import('./content-types.js').ReferencedElement} ReferencedElement */
/** @typedef {import('./content-types.js').IdentifiedMessage} IdentifiedMessage */
/** @typedef {import('./content-types.js').IdentifiedSequence} Sequence */
/** @typedef {import('./diagrams/types.js').Flow} Flow */

const SUPERSCRIPTS = ["", "", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸"];

/** 参照を持つ要素のラベルの後ろに付ける印。2 個以上は上付きの数を添える（参照は 1 要素 8 個まで）。 */
/** @param {number} count */
export function elementMark(count) {
  return count <= 1 ? "‹›" : `‹›${SUPERSCRIPTS[count] ?? count}`;
}

/**
 * 要素 `id` の参照。表に自分の項目として書かれたものだけを読む（`constructor` のような、
 * どのオブジェクトにもある名前の要素を、参照を持つと見ない）。
 * @param {Record<string, any> | undefined} table 要素の ID から値への表
 * @param {string} id
 * @returns {any}
 */
export function ownEntry(table, id) {
  return table && Object.hasOwn(table, id) ? table[id] : undefined;
}

/**
 * パーツの要素 `id` の参照。無ければ空。
 * @param {import('./content-types.js').ContentPart} part
 * @param {string} id
 * @returns {import('./content-types.js').LineReference[]}
 */
export function referencesOf(part, id) {
  const references = ownEntry(/** @type {import('./content-types.js').WithElementReferences} */ (part).element_references, id);
  return Array.isArray(references) ? references : [];
}

/**
 * sequence の message を描く順（events の順。alt と loop の中を含む）に並べる。描いた SVG の
 * message のラベルはこの順に並ぶ。
 * @param {Sequence} part
 * @returns {IdentifiedMessage[]}
 */
export function sequenceMessages(part) {
  return part.events.flatMap((event) => {
    if (event.type === "message") return [event];
    if (event.type === "alt") return event.branches.flatMap((branch) => branch.messages);
    return event.messages;
  });
}

/**
 * grid の node を source で定義した順に。同じ ID を定義し直したら、最初の位置のまま後のラベルにする（描画と同じ）。
 * @param {string} source
 * @returns {ReferencedElement[]}
 */
export function gridNodes(source) {
  /** @type {Map<string, string>} */
  const nodes = new Map();
  for (const raw of source.split("\n")) {
    const line = raw.trim();
    if (!line || line.startsWith("|") || /^(\S+)\s*->\s*(\S+?)\s*(?::\s*(.*))?$/.test(line)) continue;
    const node = line.match(/^(\S+)\s*=\s*(\?)?\s*(.*)$/);
    if (node) nodes.set(node[1], node[3]);
  }
  return [...nodes].map(([id, label]) => ({ id, label }));
}

/**
 * 参照を持つ要素を、図の中で書かれた順に。sequence は events、flow は nodes、grid は source の定義の順。
 * sequence の要素の名前は「送り手 → 受け手: ラベル」。
 * @param {import('./content-types.js').ContentPart} part
 * @returns {ReferencedElement[]}
 */
export function referencedElements(part) {
  /** @type {ReferencedElement[]} */
  let elements = [];
  if (part.type === "sequence") {
    const names = new Map(part.participants.map((participant) => [participant.id, participant.label]));
    elements = sequenceMessages(part).flatMap((message) =>
      message.id === undefined
        ? []
        : [{ id: message.id, label: `${names.get(message.from) ?? message.from} → ${names.get(message.to) ?? message.to}: ${message.label}` }],
    );
  } else if (part.type === "flow") {
    elements = part.nodes.map((node) => ({ id: node.id, label: node.label }));
  } else if (part.type === "diagram") {
    elements = gridNodes(part.source);
  }
  return elements.filter((element) => referencesOf(part, element.id).length > 0);
}

/**
 * 面の位置と前後の要素。端では、その向きの要素は null。
 * @param {ReferencedElement[]} order
 * @param {string} id
 */
export function elementStep(order, id) {
  const index = order.findIndex((element) => element.id === id);
  return {
    position: index + 1,
    total: order.length,
    previous: index > 0 ? order[index - 1].id : null,
    next: index >= 0 && index < order.length - 1 ? order[index + 1].id : null,
  };
}

/**
 * ラベルと印の間に置く単語つなぎ（U+2060）。図の折り返しは空白で切るので、空白を置くと印だけが
 * 次の行へ回ることがある。描いた後に、印の色を分けるときに空白に戻す。
 */
export const MARK_JOINER = "\u2060";

const JOINED_MARK = new RegExp(`${MARK_JOINER}‹›[²³⁴⁵⁶⁷⁸]?$`, "u");

/**
 * 描いた行で印が切れていたり、行の頭に印だけが来ていたりすれば、印とその前のラベルの 1 文字を
 * 最後の行に寄せる。図の折り返しは空白の無い行を文字の単位で切るので、単語つなぎを置いても印の
 * 中や印の前で切れることがある。行の数は変えない（描いた高さと配置をそのまま使う）。
 * @param {string[]} lines
 * @returns {string[]}
 */
export function keepMarkWhole(lines) {
  const chars = lines.map((line) => [...line]);
  const found = chars.flat().join("").match(JOINED_MARK);
  const last = chars[chars.length - 1];
  if (!found || !last) return lines;
  const markLength = [...found[0]].length;
  if (last.length > markLength) return lines;
  const tail = [];
  let need = markLength + 1;
  for (let i = chars.length - 1; i >= 0 && need > 0; i--) {
    const taken = chars[i].slice(Math.max(0, chars[i].length - need));
    chars[i] = chars[i].slice(0, chars[i].length - taken.length);
    tail.unshift(...taken);
    need -= taken.length;
  }
  chars[chars.length - 1] = tail;
  return chars.map((line) => line.join(""));
}

/**
 * sequence と flow のパーツの写しで、参照を持つ要素のラベルの後ろに印を足したもの。印もラベルの一部として
 * 描かせるので、配置と重なりの検査に印が含まれる。grid は描く view が印を足す。
 * @template {import('./content-types.js').ContentPart} T
 * @param {T} part
 * @returns {T}
 */
export function withElementMarks(part) {
  /** @param {string|undefined} id @param {string} label */
  const marked = (id, label) => {
    const count = id === undefined ? 0 : referencesOf(part, id).length;
    return count > 0 ? `${label}${MARK_JOINER}${elementMark(count)}` : label;
  };
  if (part.type === "flow") {
    return { ...part, nodes: part.nodes.map((node) => ({ ...node, label: marked(node.id, node.label) })) };
  }
  if (part.type === "sequence") {
    /** @param {IdentifiedMessage} message */
    const mark = (message) => ({ ...message, label: marked(message.id, message.label) });
    return {
      ...part,
      events: part.events.map((event) => {
        if (event.type === "message") return mark(event);
        if (event.type === "alt") return { ...event, branches: event.branches.map((branch) => ({ ...branch, messages: branch.messages.map(mark) })) };
        return { ...event, messages: event.messages.map(mark) };
      }),
    };
  }
  return part;
}

/**
 * 画面に出しうるパーツと、その保存した行。key はパーツの場所（説明のブロック、返信・発言の何番目のパーツ、
 * スレッドの引用）で、説明や会話を受け取り直してパーツの値が作り直されても同じ場所なら同じ key になる。
 * @typedef {{key: string, part: import('./content-types.js').ContentPart, lines: import('./content-types.js').PartLines | null}} ShownPart
 */

/**
 * 読んでいる説明のブロック、コメントのスレッドの引用、返信・発言のパーツを並べる。
 * @param {any} reading 読んでいる説明の版（無ければ null）
 * @param {any[]} comments
 * @param {any[]} messages
 * @returns {ShownPart[]}
 */
export function shownParts(reading, comments, messages) {
  /** @type {ShownPart[]} */
  const found = [];
  for (const section of reading?.sections ?? []) {
    for (const block of section.blocks) {
      found.push({ key: `block:${block.id}`, part: block.part, lines: ownEntry(reading.lines, block.id) ?? null });
    }
  }
  /** @param {any} post */
  const posts = (post) => {
    for (const [index, part] of (post?.parts ?? []).entries()) {
      found.push({ key: `post:${post.id}:${index}`, part, lines: ownEntry(post.lines, String(index)) ?? null });
    }
  };
  for (const comment of comments) {
    const quoted = comment.explanation?.quote?.block?.part;
    if (quoted) {
      found.push({ key: `quote:${comment.id}`, part: quoted, lines: comment.quote_lines ?? null });
    }
    if (comment.body && typeof comment.body === "object") posts({ ...comment.body, id: comment.id });
    for (const reply of comment.replies ?? []) posts(reply);
  }
  for (const message of messages) posts(message);
  return found;
}

/**
 * 覚えておいた面の図を、いま出しうるパーツから探す。同じ値のパーツがあればそれ、無ければ同じ場所のパーツ。
 * どちらでも、その要素が参照を持たなければ（要素が消えた、参照が無くなった）見つからないとする。
 * @param {ShownPart[]} candidates
 * @param {{part: import('./content-types.js').ContentPart, key: string | null, element: string}} remembered
 * @returns {ShownPart | null}
 */
export function findShownPart(candidates, remembered) {
  const same = candidates.find((candidate) => candidate.part === remembered.part)
    ?? candidates.find((candidate) => remembered.key !== null && candidate.key === remembered.key);
  return same && referencesOf(same.part, remembered.element).length > 0 ? same : null;
}

/**
 * 見方ごとに 1 つ、閉じた面を覚える。面は開いた見方のもので、別の見方へ移ると覚え、戻る操作（`Back to explanation`
 * か見方の切り替え）でその見方へ戻ると開き直す。ほかの移り方でその見方に入ったときは開き直さず、その見方の面を忘れる。
 * いまの見方で開いている面は覚えない（× か Esc で閉じれば、次に移るときに開いている面が無い）。
 * @template {{view: 'explanation' | 'code' | 'page'}} T
 */
export function panelMemory() {
  /** @type {Partial<Record<'explanation' | 'code' | 'page', T>>} */
  const parked = {};
  return {
    /**
     * @param {T | null} open いま開いている面
     * @param {'explanation' | 'code' | 'page'} view 移った先の見方
     * @param {boolean} returning 戻る操作で移ったか
     * @returns {T | null} 開き直す面
     */
    viewChanged(open, view, returning) {
      if (open && open.view === view) {
        return null;
      }
      if (open) {
        parked[open.view] = open;
      }
      const reopen = returning ? parked[view] ?? null : null;
      delete parked[view];
      return reopen;
    },
  };
}
