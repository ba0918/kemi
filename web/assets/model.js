// @ts-check
// ブラウザとテストで共有する純ロジック。DOM には触れない。

/**
 * @typedef {{ number: number, text: string, html?: string }} Line
 * @typedef {{ text: string, changed: boolean }} Segment
 * @typedef {{
 *   kind: string,
 *   old?: Line|null,
 *   new?: Line|null,
 *   old_segments?: Segment[],
 *   new_segments?: Segment[],
 *   count?: number,
 *   from?: number,
 *   to?: number,
 *   old_start?: number|null,
 *   new_start?: number|null,
 *   row?: number,
 * }} LogicalRow
 * @typedef {{
 *   id: string, path: string, old_path: string|null, status: string,
 *   add: number, del: number, binary: boolean, old_size: number, new_size: number,
 *   focus: boolean, note: string, noise: boolean, seen: boolean, collapsed: boolean,
 * }} FileEntry
 * @typedef {{
 *   kind: string, oldLine: Line|null, newLine: Line|null,
 *   oldSegments: Segment[], newSegments: Segment[],
 *   logicalIndex: number, row: number, skip: LogicalRow|null,
 *   block?: number,
 * }} DisplayLine
 */

/**
 * 各行に、ファイル全体を整列した行の中での位置（`row`）を付ける。サーバは畳んだ
 * 範囲を skip の `from` / `to` で返すので、その間の行は続き番号になる。由来は
 * この位置で変更ブロックを指す。
 * @param {LogicalRow[]} rows
 * @returns {LogicalRow[]}
 */
export function withRowIndex(rows) {
  let next = 0;
  return rows.map((row) => {
    if (row.kind === "skip") {
      const from = Number(row.from ?? next);
      next = Number(row.to ?? from);
      return { ...row, row: from };
    }
    const indexed = { ...row, row: next };
    next += 1;
    return indexed;
  });
}

/** 追加・削除・書き換えの表示行の種類。 */
const CHANGE_KINDS = new Set(["replace", "replace-old", "replace-new", "delete", "insert"]);

/**
 * @param {string} kind
 * @returns {boolean}
 */
function isChangeKind(kind) {
  return CHANGE_KINDS.has(kind);
}

/**
 * 論理行を表示行に変換する。1 列（unified）では、連続する変更を「消した行の塊 →
 * 足した行の塊」の順に並べる（書き換えの旧と新を 1 行ずつ交互にしない）。
 * `origin` を指定すると、各変更ブロックのすぐ上に由来の行を置く。行の位置（`row`）が
 * 付いていない行は、withRowIndex と同じ規則で数える。
 * @param {LogicalRow[]} rows
 * @param {"unified"|"split"} mode
 * @param {{ origin?: boolean }} [options]
 * @returns {DisplayLine[]}
 */
export function toDisplayLines(rows, mode, options = {}) {
  /** @type {DisplayLine[]} */
  const lines = [];
  /** @type {DisplayLine[]} */
  let removed = [];
  /** @type {DisplayLine[]} */
  let added = [];
  let inBlock = false;
  // 位置はここで数える。withRowIndex を通すと、作り直すたびに全行の写しを 1 回余計に作る。
  let next = 0;
  const flush = () => {
    // Why not push(...removed, ...added): 丸ごと書き換えた大きなファイルでは塊が
    // 数十万行になり、引数の数の上限を超えて RangeError になる。
    for (const line of removed) {
      lines.push(line);
    }
    for (const line of added) {
      lines.push(line);
    }
    removed = [];
    added = [];
  };
  rows.forEach((row, logicalIndex) => {
    let position = next;
    if (row.kind === "skip") {
      position = Number(row.from ?? next);
      next = Number(row.to ?? position);
    } else {
      next += 1;
    }
    const at = row.row ?? position;
    const base = {
      oldSegments: [],
      newSegments: [],
      skip: null,
      logicalIndex,
      row: at,
    };
    const changed = row.kind === "replace" || row.kind === "delete" || row.kind === "insert";
    if (!changed) {
      flush();
      inBlock = false;
    } else if (!inBlock) {
      inBlock = true;
      if (options.origin) {
        lines.push({
          ...base,
          kind: "origin",
          oldLine: null,
          newLine: null,
          block: at,
        });
      }
    }
    switch (row.kind) {
      case "equal":
        lines.push({
          ...base,
          kind: "equal",
          oldLine: row.old ?? null,
          newLine: row.new ?? null,
        });
        break;
      case "delete": {
        const line = { ...base, kind: "delete", oldLine: row.old ?? null, newLine: null };
        if (mode === "split") {
          lines.push(line);
        } else {
          removed.push(line);
        }
        break;
      }
      case "insert": {
        const line = { ...base, kind: "insert", oldLine: null, newLine: row.new ?? null };
        if (mode === "split") {
          lines.push(line);
        } else {
          added.push(line);
        }
        break;
      }
      case "replace":
        if (mode === "split") {
          lines.push({
            ...base,
            kind: "replace",
            oldLine: row.old ?? null,
            newLine: row.new ?? null,
            oldSegments: row.old_segments ?? [],
            newSegments: row.new_segments ?? [],
          });
        } else {
          removed.push({
            ...base,
            kind: "replace-old",
            oldLine: row.old ?? null,
            newLine: null,
            oldSegments: row.old_segments ?? [],
          });
          added.push({
            ...base,
            kind: "replace-new",
            oldLine: null,
            newLine: row.new ?? null,
            newSegments: row.new_segments ?? [],
          });
        }
        break;
      case "skip":
        lines.push({ ...base, kind: "skip", oldLine: null, newLine: null, skip: row });
        break;
      default:
        break;
    }
  });
  flush();
  return lines;
}

/**
 * 折りたたみ行の下に続く表示範囲（次の折りたたみ行か末尾まで）の旧・新の行番号
 * （git の `@@` と同じ意味）。下に行が無ければ null。行の無い側は null。
 * @param {LogicalRow[]} rows
 * @param {number} skipIndex
 * @returns {{ old: { start: number, end: number } | null, new: { start: number, end: number } | null } | null}
 */
export function rangeAfterSkip(rows, skipIndex) {
  /** @type {{ start: number, end: number } | null} */
  let old = null;
  /** @type {{ start: number, end: number } | null} */
  let added = null;
  /**
   * @param {{ start: number, end: number } | null} span
   * @param {number} value
   */
  const widen = (span, value) =>
    span === null
      ? { start: value, end: value }
      : { start: Math.min(span.start, value), end: Math.max(span.end, value) };
  let seen = false;
  for (let index = skipIndex + 1; index < rows.length; index += 1) {
    const row = rows[index];
    if (row.kind === "skip") {
      break;
    }
    seen = true;
    if (row.old) {
      old = widen(old, Number(row.old.number));
    }
    if (row.new) {
      added = widen(added, Number(row.new.number));
    }
  }
  return seen ? { old, new: added } : null;
}

/**
 * 行コメントの範囲が覆う行番号を、側ごとに集める。
 * @param {any[]} comments
 * @returns {Record<string, Set<number>>}
 */
function commentedNumbers(comments) {
  /** @type {Record<string, Set<number>>} */
  const commented = { old: new Set(), new: new Set() };
  for (const comment of comments.filter(hasLines)) {
    const start = Number(comment.start_line);
    const end = Number(comment.end_line ?? comment.start_line);
    for (let number = start; number <= end; number += 1) {
      commented[comment.side]?.add(number);
    }
  }
  return commented;
}

/**
 * ページが持っている行（開いた行と、まだ開いていない折りたたみ）から、畳んだ形を作り
 * 直す。変更の行と行コメントの範囲の行を見せる行とし、その前後 `context` 行を残して、
 * ほかの等しい行を折りたたみにまとめる。まだ開いていない折りたたみは畳んだ側に入れる。
 * 変更の無いファイルは畳まない（サーバの折りたたみと同じ形）。
 * @param {LogicalRow[]} rows
 * @param {any[]} comments そのファイルのコメント
 * @param {number} context
 * @returns {LogicalRow[]}
 */
export function collapseLoadedRows(rows, comments, context) {
  if (!rows.some((row) => row.kind !== "equal")) {
    return rows;
  }
  const commented = commentedNumbers(comments);
  const indexed = withRowIndex(rows);
  const mustShow = indexed.map(
    (row) =>
      row.kind !== "skip" &&
      (row.kind !== "equal" ||
        (row.old ? commented.old.has(Number(row.old.number)) : false) ||
        (row.new ? commented.new.has(Number(row.new.number)) : false)),
  );
  const shown = [...mustShow];
  let previous = -Infinity;
  indexed.forEach((row, index) => {
    if (mustShow[index]) {
      previous = Number(row.row);
    } else if (row.kind !== "skip" && Number(row.row) - previous <= context) {
      shown[index] = true;
    }
  });
  let following = Infinity;
  for (let index = indexed.length - 1; index >= 0; index -= 1) {
    const row = indexed[index];
    if (mustShow[index]) {
      following = Number(row.row);
    } else if (row.kind !== "skip" && following - Number(row.row) <= context) {
      shown[index] = true;
    }
  }

  /** @type {LogicalRow[]} */
  const collapsed = [];
  /** @type {LogicalRow | null} */
  let fold = null;
  indexed.forEach((row, index) => {
    if (shown[index]) {
      if (fold) {
        collapsed.push(fold);
        fold = null;
      }
      collapsed.push(rows[index]);
      return;
    }
    const from = Number(row.row);
    const to = row.kind === "skip" ? Number(row.to) : from + 1;
    if (fold) {
      fold.to = to;
      fold.count = to - Number(fold.from);
      return;
    }
    fold = {
      kind: "skip",
      count: to - from,
      from,
      to,
      old_start: row.kind === "skip" ? (row.old_start ?? null) : (row.old?.number ?? null),
      new_start: row.kind === "skip" ? (row.new_start ?? null) : (row.new?.number ?? null),
    };
  });
  if (fold) {
    collapsed.push(fold);
  }
  return collapsed;
}

/**
 * 表示行の色の役割。2 列では側ごとに、書き換えの旧側を削除、新側を追加の色にし、
 * 相手の無い側は色を付けない（`empty`）。1 列では `side` に null を渡し、行の側で決める。
 * @param {string} kind
 * @param {"old" | "new" | null} side
 * @returns {"del" | "add" | "empty" | ""}
 */
export function sideTone(kind, side) {
  if (side === null) {
    if (kind === "delete" || kind === "replace-old") {
      return "del";
    }
    return kind === "insert" || kind === "replace-new" ? "add" : "";
  }
  switch (kind) {
    case "replace":
      return side === "old" ? "del" : "add";
    case "delete":
      return side === "old" ? "del" : "empty";
    case "insert":
      return side === "old" ? "empty" : "add";
    default:
      return "";
  }
}

/**
 * 色の役割の記号。追加は `+`、削除は `−` で、ほかの役割には記号を付けない。
 * @param {string} tone
 * @returns {string}
 */
export function toneSign(tone) {
  return tone === "add" ? "+" : tone === "del" ? "−" : "";
}

/**
 * 位置の帯に出す、表示行の色の役割。1 列の行は sideTone のとおりで、2 列の書き換えの行
 * （旧と新を 1 行に並べる）は追加の色にする。
 * @param {string} kind
 * @returns {string}
 */
export function rulerTone(kind) {
  return kind === "replace" ? "add" : sideTone(kind, null);
}

/**
 * 位置の帯に出す、描画表示のブロックの印（R-RENDER）の色の役割。消したブロックは削除、
 * 足したブロックと旧と新を重ねたブロックは追加の色にする。
 * @param {string} mark
 * @returns {string}
 */
export function blockTone(mark) {
  if (mark === "deleted") {
    return "del";
  }
  return mark === "unchanged" ? "" : "add";
}

/**
 * 各行の上端オフセット（最後に全体の高さ）を返す。
 * @param {number[]} heights
 * @returns {number[]}
 */
export function lineOffsets(heights) {
  /** @type {number[]} */
  const offsets = [0];
  let total = 0;
  for (const height of heights) {
    total += height;
    offsets.push(total);
  }
  return offsets;
}

/**
 * 位置 `position` に差しかかっている表示行。位置が末尾より先なら最後の行。
 * @param {number[]} offsets 表示行の上端（最後に全体の高さ）
 * @param {number} position
 * @returns {number}
 */
export function rowAtOffset(offsets, position) {
  const total = offsets.length - 1;
  if (total <= 0) {
    return 0;
  }
  return firstIndexAtOrBefore(offsets, Math.max(0, position), total - 1);
}

/**
 * 表示行の見分け。ファイル全体での行の位置と表示行の種類で決めるので、折りたたみの
 * 展開や由来の出し入れで並びが変わっても、同じ中身の行は同じ見分けになる。
 * @param {DisplayLine} line
 * @returns {string}
 */
export function displayRowKey(line) {
  return `${line.row}:${line.kind}`;
}

/**
 * 表示行を作り直したとき、測った高さを残る行へ移す。捨てると、見えていない上の行が
 * 既定の高さに詰まって、読んでいた位置がずれる。
 * @param {DisplayLine[]} previous 作り直す前の表示行
 * @param {number[]} heights その表示行の高さ
 * @param {DisplayLine[]} next 作り直した表示行
 * @param {number} defaultHeight まだ測っていない行の高さ
 * @returns {number[]}
 */
export function carryHeights(previous, heights, next, defaultHeight) {
  /** @type {Map<string, number>} */
  const measured = new Map();
  previous.forEach((line, index) => {
    const height = heights[index];
    if (height !== undefined && height !== defaultHeight) {
      measured.set(displayRowKey(line), height);
    }
  });
  return next.map((line) => measured.get(displayRowKey(line)) ?? defaultHeight);
}

/**
 * 作り直した表示行の中で、覚えておいた行の位置。その行が消えていれば、ファイルの
 * 同じ位置から後で最初に残っている行を返す。どちらも無ければ -1。
 * @param {DisplayLine[]} display
 * @param {{ key: string, row: number }} anchor
 * @returns {number}
 */
export function anchorIndex(display, anchor) {
  let nearest = -1;
  for (let index = 0; index < display.length; index += 1) {
    const line = display[index];
    if (displayRowKey(line) === anchor.key) {
      return index;
    }
    if (nearest < 0 && line.row >= anchor.row) {
      nearest = index;
    }
  }
  return nearest;
}

/**
 * 表示中の窓を求める。`end` は含まない。
 * @param {number[]} offsets
 * @param {number} scrollTop
 * @param {number} viewportHeight
 * @param {number} overscan
 * @returns {{ start: number, end: number }}
 */
export function windowFor(offsets, scrollTop, viewportHeight, overscan) {
  const total = offsets.length - 1;
  if (total <= 0) {
    return { start: 0, end: 0 };
  }
  const top = Math.max(0, scrollTop);
  const first = firstIndexAtOrBefore(offsets, top, total);
  const bottom = top + Math.max(0, viewportHeight);
  const last = firstIndexAtOrAfter(offsets, bottom, total);
  return {
    start: Math.max(0, first - overscan),
    end: Math.min(total, last + overscan),
  };
}

/**
 * @param {number[]} offsets
 * @param {number} value
 * @param {number} total
 * @returns {number}
 */
function firstIndexAtOrBefore(offsets, value, total) {
  let low = 0;
  let high = total;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (offsets[middle] <= value) {
      low = middle;
    } else {
      high = middle - 1;
    }
  }
  return low;
}

/**
 * @param {number[]} offsets
 * @param {number} value
 * @param {number} total
 * @returns {number}
 */
function firstIndexAtOrAfter(offsets, value, total) {
  let low = 0;
  let high = total;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (offsets[middle] < value) {
      low = middle + 1;
    } else {
      high = middle;
    }
  }
  return low;
}

/**
 * ファイルツリーの中の矢印キーの行き先（R-VIEW）。rows はツリーの見えている項目を上から並べたもの。
 * head は見出し（グループ・ディレクトリ）、open はその開閉、parent は親の見出しの位置（無ければ -1）。
 * @param {string} key
 * @param {ReadonlyArray<{ head: boolean, open: boolean, parent: number }>} rows
 * @param {number} index いまフォーカスのある項目の位置
 * @returns {{ type: "focus", index: number } | { type: "toggle" } | { type: "none" }}
 */
export function treeKeyMove(key, rows, index) {
  const row = rows[index];
  if (!row) {
    return { type: "none" };
  }
  /** @param {number} next */
  const focus = (next) => (next >= 0 && next < rows.length && next !== index ? { type: /** @type {const} */ ("focus"), index: next } : { type: /** @type {const} */ ("none") });
  switch (key) {
    case "ArrowDown":
      return focus(index + 1);
    case "ArrowUp":
      return focus(index - 1);
    case "Home":
      return focus(0);
    case "End":
      return focus(rows.length - 1);
    case "ArrowRight":
      if (!row.head) {
        return { type: "none" };
      }
      return row.open ? (rows[index + 1]?.parent === index ? focus(index + 1) : { type: "none" }) : { type: "toggle" };
    case "ArrowLeft":
      if (row.head && row.open) {
        return { type: "toggle" };
      }
      return focus(row.parent);
    default:
      return { type: "none" };
  }
}

/**
 * コードの見方のキー操作の一覧（R-KEYS）。`?` で開く一覧はこれを並べる。下の keyAction の割り当てと
 * 食い違わないことはテストが確かめる。
 * @type {ReadonlyArray<{ keys: string[], label: string }>}
 */
export const KEY_HELP = [
  { keys: ["j", "k"], label: "Next / previous file" },
  { keys: ["g", "G"], label: "First / last file" },
  { keys: ["n", "p"], label: "Next / previous change" },
  { keys: ["v"], label: "Mark the file as seen, or not" },
  { keys: ["s", "u"], label: "2 columns / 1 column" },
  { keys: ["w"], label: "Wrap long lines, or not" },
  { keys: ["r"], label: "Rendered / source view" },
];

/**
 * @param {string} key
 * @param {number} count
 * @param {number} index
 * @param {boolean} [wrap]
 * @returns {{ type: string, index?: number, mode?: string, value?: boolean, direction?: 1 | -1 }}
 */
export function keyAction(key, count, index, wrap = false) {
  switch (key) {
    case "j":
      return { type: "file", index: Math.min(count - 1, index + 1) };
    case "k":
      return { type: "file", index: Math.max(0, index - 1) };
    case "s":
      return { type: "mode", mode: "split" };
    case "u":
      return { type: "mode", mode: "unified" };
    case "w":
      return { type: "wrap", value: !wrap };
    case "G":
      return { type: "file", index: Math.max(0, count - 1) };
    case "g":
      return { type: "file", index: 0 };
    case "n":
      return { type: "nav", direction: 1 };
    case "p":
      return { type: "nav", direction: -1 };
    case "v":
      return { type: "seen" };
    case "r":
      return { type: "rendered" };
    default:
      return { type: "none" };
  }
}

/**
 * @param {FileEntry[]} files
 * @param {{ focusOnly: boolean, sortBySize: boolean }} options
 * @returns {FileEntry[]}
 */
export function filterAndSortFiles(files, options) {
  const filtered = options.focusOnly
    ? files.filter((file) => file.focus)
    : files.slice();
  if (!options.sortBySize) {
    return filtered;
  }
  return filtered.sort(
    (left, right) => right.add + right.del - (left.add + left.del),
  );
}

/**
 * @param {FileEntry} file
 * @param {Record<string, boolean>} collapsedMap
 * @returns {boolean}
 */
export function collapseDefault(file, collapsedMap) {
  if (Object.prototype.hasOwnProperty.call(collapsedMap, file.id)) {
    return collapsedMap[file.id];
  }
  return Boolean(file.collapsed);
}

/**
 * コメントの位置表示。ファイル全体は行を持たない。
 * @param {any} comment
 * @returns {string}
 */
export function commentLabel(comment) {
  if (comment.explanation || comment.target_type === "explanation") {
    return `Explanation · revision ${comment.explanation.revision}`;
  }
  if (comment.page) {
    const count = comment.page.places.length;
    return `${comment.page.width}px · ${count} ${count === 1 ? "place" : "places"}`;
  }
  if (!hasLines(comment)) {
    return "Whole file";
  }
  const side = comment.side === "new" ? "New side" : "Old side";
  const single =
    comment.end_line === null ||
    comment.end_line === undefined ||
    comment.end_line === comment.start_line;
  return single
    ? `${side} ${comment.start_line}`
    : `${side} ${comment.start_line}–${comment.end_line}`;
}

/**
 * ページへのコメント（live.md の R-PAGE-COMMENT）を付けた表示幅。今見ているページと表示幅で付けたもの
 * （とページへのコメントでないもの）は null。別の幅で付けたものには付けた幅を出し、押すとそこへ移る。
 * @param {any} comment
 * @param {{ page: string, width: number } | null} shown 今見ているページと表示幅（ページの見方でなければ null）
 * @returns {number | null}
 */
export function pageCommentElsewhere(comment, shown) {
  if (!comment.page) {
    return null;
  }
  const here = shown !== null && shown.page === comment.page.url && shown.width === comment.page.width;
  return here ? null : comment.page.width;
}

/**
 * suggestion は新側の行コメントにだけ付く。
 * @param {string} side
 * @returns {boolean}
 */
export function suggestionAllowed(side) {
  return side === "new";
}

/**
 * コミット範囲の最終形のグループに添える文。最終形のグループの題は `from...to`（merge-base から to までの差分）で、
 * 上部の題の `from..to` と点の数だけが違って見えるので、意味を文で示す（R-VIEW）。最終形でなければ null。
 * @param {string} groupTitle
 * @param {string | null} unit 表示中のグループ単位
 * @returns {string | null}
 */
export function mergeBaseNote(groupTitle, unit) {
  const dots = groupTitle.indexOf("...");
  if (unit !== "file" || dots <= 0) {
    return null;
  }
  return `from the merge base of ${groupTitle.slice(0, dots)} and ${groupTitle.slice(dots + 3)}`;
}

/**
 * コメントを編集するときの suggestion の入力欄の初めの文字列。suggestion の無いコメントでも
 * 空にせず対象の行で始める。空のまま suggestion にすると行の削除を意味するため（R-COMMENT）。
 * @param {{ quote?: string[] | null, suggestion?: { replacement: string } | null }} comment
 * @returns {string}
 */
export function editingSuggestionText(comment) {
  return comment.suggestion ? comment.suggestion.replacement : (comment.quote ?? []).join("\n");
}

/**
 * 下書きをレビューとファイルとコメント位置ごとに分ける localStorage のキー。ファイルの id はレビューごとに
 * 振り直すので、レビューで分けないと、同じ待ち受けポートで開いた別のレビューに前の下書きが出る。
 * @param {string} fileId
 * @param {{ side: string, start: number, end: number } | null} selection
 * @param {string | null | undefined} review レビューの id（エージェント用の API が無いレビューでは無い）
 * @returns {string}
 */
export function draftKey(fileId, selection, review) {
  const prefix = review ? `kemi-draft:${review}:${fileId}` : `kemi-draft:${fileId}`;
  if (!selection) {
    return `${prefix}:file`;
  }
  return `${prefix}:${selection.side}:${selection.start}-${selection.end}`;
}

/**
 * ハイライトボタンを押した後のそのファイルの指定。
 * null はファイル既定（上限内なら有効）に戻すことを表す。
 * @param {boolean} enabled
 * @param {boolean} capable
 * @returns {"on" | "off" | null}
 */
export function nextHighlightOverride(enabled, capable) {
  if (enabled) {
    return "off";
  }
  if (capable) {
    return null;
  }
  return "on";
}

/**
 * 状態の 1 文字（A 追加 / D 削除 / R 改名 / M 変更）。
 * @param {string} status
 * @returns {string}
 */
export function statusLetter(status) {
  switch (status) {
    case "add":
      return "A";
    case "delete":
      return "D";
    case "rename":
      return "R";
    default:
      return "M";
  }
}

/**
 * 件名がコミットの種類で始まるとき（例 `feat: `、`fix(ui)!: `）、`:` の前までの種類と
 * 残りの件名に分ける。形式に合わない件名は null。
 * @param {string} subject
 * @returns {{ type: string, title: string } | null}
 */
export function commitTypeBox(subject) {
  const match = /^([a-z]+(?:\([^()]*\))?!?): (.+)$/s.exec(subject);
  return match ? { type: match[1], title: match[2] } : null;
}

/**
 * 行を持つコメント（ファイル全体へのコメントでない）か。
 * @param {any} comment
 * @returns {boolean}
 */
export function hasLines(comment) {
  return comment.start_line !== null && comment.start_line !== undefined;
}

/**
 * コメントが指す論理行（側と行番号）の表示行 index。指された行だけを 1 回の走査で探し、
 * 探す行が無ければ走査しない（50 万行のファイルで、全行の表を描き直しのたびに作らない）。
 * @param {DisplayLine[]} display
 * @param {{ side: string, number: number }[]} targets
 * @param {boolean} first 同じ行が複数の表示行にあるとき、最初（true）か最後（false）を取る
 * @returns {Map<string, number>} `${side}:${number}` から表示行 index
 */
function locateLines(display, targets, first) {
  /** @type {Map<string, number>} */
  const found = new Map();
  if (targets.length === 0) {
    return found;
  }
  /** @type {Record<string, Set<number>>} */
  const wanted = { old: new Set(), new: new Set() };
  for (const target of targets) {
    wanted[target.side]?.add(target.number);
  }
  /**
   * @param {string} side
   * @param {Line | null} line
   * @param {number} index
   */
  const record = (side, line, index) => {
    if (!line) {
      return;
    }
    const number = Number(line.number);
    if (!wanted[side].has(number)) {
      return;
    }
    const key = `${side}:${number}`;
    if (!first || !found.has(key)) {
      found.set(key, index);
    }
  };
  for (let index = 0; index < display.length; index += 1) {
    record("old", display[index].oldLine, index);
    record("new", display[index].newLine, index);
  }
  return found;
}

/**
 * 変更間の移動で止まる場所（表示行の位置、昇順）。変更ブロックの先頭（由来の行が
 * あればその行）と、ブロックの外で始まる行コメントの範囲の最初の行。ブロックの中で
 * 始まるコメントはブロックの先頭で一緒に止まり、ファイル全体のコメントは含めない。
 * @param {DisplayLine[]} display
 * @param {any[]} comments
 * @returns {number[]}
 */
export function navStops(display, comments) {
  /** @type {Set<number>} */
  const stops = new Set();
  const inBlock = new Array(display.length).fill(false);
  let blockStart = -1;
  display.forEach((line, index) => {
    if (line.kind === "origin" || isChangeKind(line.kind)) {
      if (blockStart < 0) {
        blockStart = index;
        stops.add(index);
      }
      inBlock[index] = true;
      return;
    }
    blockStart = -1;
  });
  const lineComments = comments.filter(hasLines);
  const anchors = locateLines(
    display,
    lineComments.map((comment) => ({ side: comment.side, number: Number(comment.start_line) })),
    true,
  );
  for (const comment of lineComments) {
    const index = anchors.get(`${comment.side}:${Number(comment.start_line)}`);
    if (index !== undefined && !inBlock[index]) {
      stops.add(index);
    }
  }
  return [...stops].sort((left, right) => left - right);
}

/**
 * 「現在」と n / p の移り先を決める表示の状態（R-NAV）。
 * @typedef {{ scrollTop: number, viewportHeight: number, contentHeight: number }} NavView
 */

/**
 * 表示がこれ以上下へ進めないか。全体が表示領域に収まるファイルもここに入る。
 * @param {NavView} view
 * @returns {boolean}
 */
function atMaxScroll(view) {
  return view.scrollTop >= view.contentHeight - view.viewportHeight - 1;
}

/**
 * いま見ている止まる場所（R-NAV）。移動の記録は使わず、そのときの表示の状態から決める。
 * まだ最初の止まる場所に届いていなければ -1。
 *
 * 末尾まで進めないときは、見えている止まる場所をすべて通過済みとみなす。基準線より下でも、
 * 読み手にはもう見えていて、そこへ送ることもできないため。
 * @param {number[]} tops 止まる場所の上端（昇順）
 * @param {NavView} view
 * @param {number} margin 表示領域の上端から引く基準線までの距離
 * @returns {number}
 */
export function navCurrentIndex(tops, view, margin) {
  if (atMaxScroll(view)) {
    const bottom = view.scrollTop + view.viewportHeight;
    let current = -1;
    tops.forEach((top, index) => {
      if (top < bottom + 1) {
        current = index;
      }
    });
    return current;
  }
  return currentStopIndex(tops, view.scrollTop + margin);
}

/**
 * n の移り先の止まる場所。現在が最後なら null（次のファイルへ）。
 * @param {number[]} tops
 * @param {NavView} view
 * @param {number} margin
 * @returns {number | null}
 */
export function navNextTarget(tops, view, margin) {
  const next = navCurrentIndex(tops, view, margin) + 1;
  return next < tops.length ? next : null;
}

/**
 * p の移り先の止まる場所。現在より前で、送ると実際に表示が上へ戻る最後のもの。
 * どれも戻らなければ null（前のファイルへ）。
 * @param {number[]} tops
 * @param {NavView} view
 * @param {number} margin
 * @returns {number | null}
 */
export function navPrevTarget(tops, view, margin) {
  const current = navCurrentIndex(tops, view, margin);
  for (let index = Math.min(current, tops.length) - 1; index >= 0; index -= 1) {
    if (Math.max(0, tops[index] - margin) < view.scrollTop - 1) {
      return index;
    }
  }
  return null;
}

/**
 * ファイルに止まる場所がありそうか。内容を読まずにメタデータで決める。バイナリと、
 * 畳まれたノイズと、変更もコメントも無いファイル（改名だけなど）は持たない。
 * @param {FileEntry} file
 * @param {any[]} comments そのファイルのコメント
 * @param {Record<string, boolean>} collapsedMap
 * @returns {boolean}
 */
export function hasStops(file, comments, collapsedMap) {
  if (file.binary || collapseDefault(file, collapsedMap)) {
    return false;
  }
  if (file.add + file.del > 0) {
    return true;
  }
  return comments.some(hasLines);
}

/**
 * 内容を読んだファイルに止まる場所があるか。改行コードだけ、または最終行の改行だけの
 * 変更は、増減数があっても表示では変更ブロックにならない（R-VIEW）ので、読んだ行で決める。
 * @param {LogicalRow[]} rows
 * @param {any[]} comments そのファイルのコメント
 * @returns {boolean}
 */
export function hasLoadedStops(rows, comments) {
  // 変更の行があれば変更ブロックがある。大きなファイルで表示行を作る手間を省く。
  if (rows.some((row) => isChangeKind(row.kind))) {
    return true;
  }
  return navStops(toDisplayLines(rows, "unified"), comments).length > 0;
}

/**
 * 見えている順で、次（`direction` 1）か前（-1）の移動先のファイル。見たのファイルも
 * 飛ばさない。端では null。`navigable` には候補の位置も渡すので、呼び手は同じ位置の
 * ほかの並びを探し直さずに引ける。
 * @param {FileEntry[]} files
 * @param {number} index 今のファイルの位置
 * @param {1 | -1} direction
 * @param {(file: FileEntry, index: number) => boolean} navigable
 * @returns {number | null}
 */
export function nextFileIndex(files, index, direction, navigable) {
  for (let next = index + direction; next >= 0 && next < files.length; next += direction) {
    if (navigable(files[next], next)) {
      return next;
    }
  }
  return null;
}

/**
 * 今の位置で見ている止まる場所（上端が位置以上に来ていない最後のもの）。まだ最初の
 * 止まる場所より上なら -1。
 * @param {number[]} tops
 * @param {number} position
 * @returns {number}
 */
function currentStopIndex(tops, position) {
  let current = -1;
  tops.forEach((top, index) => {
    if (top <= position + 1) {
      current = index;
    }
  });
  return current;
}

/** 位置の帯の印の種類と、1 画素の中で重なったときの印。 */
const RULER_KINDS = /** @type {const} */ (["add", "del", "note"]);

/**
 * スクロールバーの横の帯に置く印（R-NAV）。行ごとの種類（`add` / `del` / `note` / 空）を
 * 行の位置で帯の高さに縮め、同じ種類が続く画素をまとめる。印の数は帯の高さの 3 倍を
 * 超えないので、50 万行でも DOM に全行を描かない。
 * @param {string[]} kinds 表示行ごとの種類
 * @param {number[]} offsets 表示行の上端（最後に全体の高さ）
 * @param {number} height 帯の高さ（画素）
 * @returns {{ kind: string, top: number, bottom: number }[]}
 */
export function rulerMarks(kinds, offsets, height) {
  const total = offsets[offsets.length - 1] || 0;
  const rows = Math.max(0, Math.floor(height));
  if (total <= 0 || rows === 0) {
    return [];
  }
  const masks = new Uint8Array(rows);
  kinds.forEach((kind, index) => {
    const bit = RULER_KINDS.indexOf(/** @type {any} */ (kind));
    if (bit < 0) {
      return;
    }
    const top = Math.min(rows - 1, Math.floor((offsets[index] / total) * rows));
    const bottom = Math.min(rows, Math.max(top + 1, Math.ceil((offsets[index + 1] / total) * rows)));
    for (let row = top; row < bottom; row += 1) {
      masks[row] |= 1 << bit;
    }
  });
  /** @type {{ kind: string, top: number, bottom: number }[]} */
  const marks = [];
  RULER_KINDS.forEach((kind, bit) => {
    let start = -1;
    for (let row = 0; row <= rows; row += 1) {
      const on = row < rows && (masks[row] & (1 << bit)) !== 0;
      if (on && start < 0) {
        start = row;
      } else if (!on && start >= 0) {
        marks.push({ kind, top: start, bottom: row });
        start = -1;
      }
    }
  });
  return marks.sort(
    (left, right) =>
      left.top - right.top || RULER_KINDS.indexOf(/** @type {any} */ (left.kind)) - RULER_KINDS.indexOf(/** @type {any} */ (right.kind)),
  );
}

/** @type {Record<string, string>} */
const UNIT_LABELS = { file: "Final state", commit: "Per commit" };

/**
 * グループ単位の画面での呼び名。知らない単位は、サーバが返した名前のまま出す。
 * @param {string} unit
 * @returns {string}
 */
export function unitLabel(unit) {
  return UNIT_LABELS[unit] || unit;
}

const UNIT_SWITCH_ORDER = ["file", "commit"];

/**
 * グループ単位の切り替えのボタンの並び。起動時の単位に関わらず「最終形 | コミットごと」。
 * @template {{ unit: string }} T
 * @param {T[]} units サーバーから受け取った単位の状態（起動時の単位が先頭）
 * @returns {T[]}
 */
export function unitSwitchOrder(units) {
  const rank = (/** @type {T} */ status) => {
    const index = UNIT_SWITCH_ORDER.indexOf(status.unit);
    return index < 0 ? UNIT_SWITCH_ORDER.length : index;
  };
  return [...units].sort((left, right) => rank(left) - rank(right));
}

/**
 * グループ単位を切り替えたときに出すファイル。同じパスの最初のファイル（コミットごと
 * ではそのパスを含む最初のコミット）、無ければ先頭。ファイルが無ければ -1。
 * @param {{ file: FileEntry, group: any }[]} entries 切り替え先の単位の並び
 * @param {string} path
 * @returns {number}
 */
export function unitSwitchTarget(entries, path) {
  if (entries.length === 0) {
    return -1;
  }
  const found = entries.findIndex((entry) => entry.file.path === path);
  return found < 0 ? 0 : found;
}

/**
 * 由来の「このコミットで見る」の移り先。そのコミットのグループの、そのコミット時点の
 * パスのファイル。旧側の移り先は、そのコミットの旧側のパス（改名なら改名元）で探す。
 * @param {{ file: FileEntry, group: any }[]} entries コミットごとの単位の並び
 * @param {string} sha
 * @param {{ path: string, side: string, line: number }} target
 * @returns {number}
 */
export function originJumpTarget(entries, sha, target) {
  return entries.findIndex((entry) => {
    if (entry.group.id !== sha) {
      return false;
    }
    const path = target.side === "old" ? entry.file.old_path ?? entry.file.path : entry.file.path;
    return path === target.path;
  });
}

/**
 * 見た数と全数。全部見たら done（「閲」の印を出す）。
 * @param {FileEntry[]} files
 * @returns {{ seen: number, total: number, done: boolean }}
 */
export function seenProgress(files) {
  const seen = files.filter((file) => file.seen).length;
  return { seen, total: files.length, done: files.length > 0 && seen === files.length };
}

/**
 * 更新バッジの出し方（serve.md の R-LIVE）。サーバが見張りを作れなかったときは、更新の通知が届かないので、
 * 再取得の入口として出し続ける。再取得の間は押せても新しいことが無いので隠し、submit の後は再取得しない
 * ので隠す。見張れているときは、更新の通知が来たときだけ出す。`short` は狭い幅で文言の代わりに出す短い形。
 * @param {{ updateAvailable: boolean, watcherUnavailable: boolean, refreshing: boolean, submitted: boolean }} input
 * @returns {{ hidden: boolean, label: string, short: string, title: string }}
 */
export function updateBadgeView({ updateAvailable, watcherUnavailable, refreshing, submitted }) {
  if (!watcherUnavailable) {
    return { hidden: !updateAvailable, label: "Update available", short: "Update", title: "" };
  }
  return {
    hidden: refreshing || submitted,
    label: "Check for changes",
    short: "Check",
    title: "kemi cannot watch for changes here. Press to load the latest changes.",
  };
}

/**
 * 行コメントの範囲に入る表示行（行番号の欄の左端にコメントの色の線を付ける行）。
 * @param {DisplayLine[]} display
 * @param {any[]} comments
 * @returns {Set<number>}
 */
export function commentedLines(display, comments) {
  /** @type {Set<number>} */
  const covered = new Set();
  const old = lineRanges(comments, "old");
  const added = lineRanges(comments, "new");
  if (old.length === 0 && added.length === 0) {
    return covered;
  }
  // 表示行ごとに行コメントを全部調べると O(表示行 × 行コメント) になり、覆う行番号の集合を作って
  // 引くと、行コメントが少ないときに集合を作って引く分だけ遅い。側ごとの行番号は表示行の順に
  // 増えるので、範囲を始まりの順に並べて、走査の位置を進めながら判定する。
  const inOld = rangeSweep(old);
  const inNew = rangeSweep(added);
  display.forEach((line, index) => {
    if (
      (line.oldLine && inOld(Number(line.oldLine.number))) ||
      (line.newLine && inNew(Number(line.newLine.number)))
    ) {
      covered.add(index);
    }
  });
  return covered;
}

/**
 * 片側の行コメントの範囲を、始まりの順に並べたもの。
 * @param {any[]} comments
 * @param {"old" | "new"} side
 * @returns {{ start: number, end: number }[]}
 */
function lineRanges(comments, side) {
  /** @type {{ start: number, end: number }[]} */
  const ranges = [];
  for (const comment of comments) {
    if (hasLines(comment) && comment.side === side) {
      const start = Number(comment.start_line);
      ranges.push({ start, end: Number(comment.end_line ?? start) });
    }
  }
  return ranges.sort((left, right) => left.start - right.start);
}

/**
 * 増えていく行番号を順に渡すと、その番号がどれかの範囲に入るかを返す判定。始まりが渡した番号
 * 以下の範囲の終わりの最大を覚えておく（範囲は重なっても、ほかを含んでもよい）。番号が戻ったら
 * 最初から数え直す。
 * @param {{ start: number, end: number }[]} ranges 始まりの順に並べた範囲
 * @returns {(number: number) => boolean}
 */
function rangeSweep(ranges) {
  let next = 0;
  let reach = -Infinity;
  let last = -Infinity;
  return (number) => {
    if (number < last) {
      next = 0;
      reach = -Infinity;
    }
    last = number;
    while (next < ranges.length && ranges[next].start <= number) {
      reach = Math.max(reach, ranges[next].end);
      next += 1;
    }
    return number <= reach;
  };
}

/**
 * 開いたスレッドの上に見せる、行コメントの対象の行とその前後 `context` 行。並びの行は
 * コメントの側のものだけを見て、変更の行はその側の色（新側は追加、旧側は削除）にし、範囲の
 * 中の行を当たりにする。並びにその範囲の行が無ければ、コメントが覚えている対象の行（quote）。
 * ファイル全体へのコメントには対象の行が無い。
 * @param {LogicalRow[]} rows
 * @param {any} comment
 * @param {number} context
 * @returns {{ text: string, tone: string, hit: boolean }[]}
 */
export function threadContextLines(rows, comment, context) {
  if (!hasLines(comment)) {
    return [];
  }
  const start = Number(comment.start_line);
  const end = Number(comment.end_line ?? comment.start_line);
  /** @type {{ text: string, tone: string, hit: boolean }[]} */
  const lines = [];
  for (const row of rows) {
    const line = comment.side === "new" ? row.new : row.old;
    if (!line) {
      continue;
    }
    const number = Number(line.number);
    if (number < start - context || number > end + context) {
      continue;
    }
    const changed = row.kind !== "equal";
    const tone = !changed ? "" : comment.side === "new" ? "add" : "del";
    lines.push({ text: line.text, tone, hit: number >= start && number <= end });
  }
  if (lines.length > 0) {
    return lines;
  }
  return (comment.quote || []).map((/** @type {string} */ text) => ({ text, tone: "", hit: true }));
}

/**
 * コメントの追加・編集・削除の前後で、コメントの件数が変わったファイル（グループとパス）。
 * ツリーのコメント件数の札は、このファイルの項目だけを描き直せば足りる。
 * @param {any[]} before
 * @param {any[]} after
 * @returns {{ group_id: string, path: string }[]}
 */
export function commentCountChanges(before, after) {
  /** @type {Map<string, { group_id: string, path: string, delta: number }>} */
  const files = new Map();
  /**
   * @param {any} comment
   * @param {number} delta
   */
  const count = (comment, delta) => {
    if (comment.explanation || comment.target_type === "explanation") return;
    const key = JSON.stringify([comment.group_id, comment.path]);
    const found = files.get(key) ?? { group_id: comment.group_id, path: comment.path, delta: 0 };
    found.delta += delta;
    files.set(key, found);
  };
  before.forEach((comment) => count(comment, -1));
  after.forEach((comment) => count(comment, 1));
  return [...files.values()]
    .filter((file) => file.delta !== 0)
    .map(({ group_id, path }) => ({ group_id, path }));
}

/**
 * 送信の確認ダイアログに出す数。コメントは両方のグループ単位の合計、見たは表示中の単位。
 * @param {any[]} comments
 * @param {FileEntry[]} files
 * @returns {{ comments: number, suggestions: number, seen: number, total: number, unseen: number }}
 */
export function submitSummary(comments, files) {
  const progress = seenProgress(files);
  return {
    comments: comments.length,
    suggestions: comments.filter((comment) => Boolean(comment.suggestion)).length,
    seen: progress.seen,
    total: progress.total,
    unseen: progress.total - progress.seen,
  };
}

/**
 * 数と名詞を並べ、1 のときだけ単数形にする。名詞は s を足すだけで複数形になるものに限る。
 * @param {number} count
 * @param {string} noun
 * @returns {string}
 */
export function countLabel(count, noun) {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}

/**
 * 返信の数。reply は s を足すだけでは複数形にならないので、countLabel とは別に持つ。
 * @param {number} count
 * @returns {string}
 */
export function replyCountLabel(count) {
  return `${count} ${count === 1 ? "reply" : "replies"}`;
}

/**
 * @param {number} bytes
 * @returns {string}
 */
export function formatBytes(bytes) {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = "B";
  for (const candidate of units) {
    if (value < 1024) {
      break;
    }
    value /= 1024;
    unit = candidate;
  }
  return `${value.toFixed(1)} ${unit}`;
}

/**
 * @typedef {{ type: "file", name: string, file: FileEntry }} FileNode
 * @typedef {{ type: "dir", name: string, path: string, children: TreeNode[] }} DirNode
 * @typedef {FileNode | DirNode} TreeNode
 */

/**
 * 表示順のファイルを、パスのディレクトリで入れ子にしたツリーへ分ける。
 * ディレクトリとファイルの順は入力の先着順を保つ（既定は入力順のため）。
 * @param {FileEntry[]} files
 * @returns {TreeNode[]}
 */
function buildFileTree(files) {
  /** @type {TreeNode[]} */
  const roots = [];
  /** @type {Map<string, DirNode>} */
  const directories = new Map();
  for (const file of files) {
    const segments = file.path.split("/");
    let children = roots;
    let prefix = "";
    for (let index = 0; index < segments.length - 1; index += 1) {
      prefix = prefix ? `${prefix}/${segments[index]}` : segments[index];
      let directory = directories.get(prefix);
      if (!directory) {
        directory = {
          type: "dir",
          name: segments[index],
          path: prefix,
          children: [],
        };
        directories.set(prefix, directory);
        children.push(directory);
      }
      children = directory.children;
    }
    children.push({
      type: "file",
      name: segments[segments.length - 1],
      file,
    });
  }
  return roots;
}

/**
 * グループごとのディレクトリツリーを作る。
 * @param {{ file: FileEntry, group: any }[]} entries
 * @returns {{ group: any, nodes: TreeNode[] }[]}
 */
export function buildTree(entries) {
  /** @type {Map<string, { group: any, files: FileEntry[] }>} */
  const groups = new Map();
  for (const entry of entries) {
    let bucket = groups.get(entry.group.id);
    if (!bucket) {
      bucket = { group: entry.group, files: [] };
      groups.set(entry.group.id, bucket);
    }
    bucket.files.push(entry.file);
  }
  return [...groups.values()].map((bucket) => ({
    group: bucket.group,
    nodes: buildFileTree(bucket.files),
  }));
}

/**
 * ツリーに描かれる順（グループ、その中のディレクトリとファイルを上から）に並べ直す。
 * 次のファイル（n / p、j / k）はこの順で決める（R-NAV）。この順のまま `buildTree` に
 * 渡しても、描かれるツリーは変わらない。
 * @template {{ file: FileEntry, group: any }} T
 * @param {T[]} entries
 * @returns {T[]}
 */
export function treeOrder(entries) {
  const byId = new Map(entries.map((item) => [item.file.id, item]));
  /** @type {T[]} */
  const order = [];
  /** @param {TreeNode[]} nodes */
  const walk = (nodes) => {
    for (const node of nodes) {
      if (node.type === "dir") {
        walk(node.children);
      } else {
        order.push(/** @type {T} */ (byId.get(node.file.id)));
      }
    }
  };
  for (const { nodes } of buildTree(entries)) {
    walk(nodes);
  }
  return order;
}

/**
 * コメントを、表示行の直下へ貼る位置に振り分ける。
 * ファイル全体のコメントと、表示行に見つからないコメントは floating に残す。
 * @param {DisplayLine[]} displayLines
 * @param {any[]} comments
 * @returns {{ byLine: Map<number, any[]>, floating: any[] }}
 */
export function placeThreads(displayLines, comments) {
  const anchors = locateLines(
    displayLines,
    comments.filter(hasLines).map((comment) => ({
      side: comment.side,
      number: Number(comment.end_line ?? comment.start_line),
    })),
    false,
  );
  /** @type {Map<number, any[]>} */
  const byLine = new Map();
  /** @type {any[]} */
  const floating = [];
  for (const comment of comments) {
    // 範囲のコメントは範囲の最後の行の直下に置き、範囲の行を上下に分けない。
    const last = comment.end_line ?? comment.start_line;
    const key = hasLines(comment) ? `${comment.side}:${Number(last)}` : null;
    const index = key === null ? -1 : anchors.get(key) ?? -1;
    if (index < 0) {
      floating.push(comment);
      continue;
    }
    const list = byLine.get(index) || [];
    list.push(comment);
    byLine.set(index, list);
  }
  return { byLine, floating };
}

/**
 * 描画表示のブロック。`data-kemi-block` と同じ側と行レンジ、変更の印（R-RENDER）。
 * @typedef {{ side: string, start: number, end: number, mark: string }} RenderedBlock
 */

/**
 * 描画表示でコメントを置くブロック（R-RENDER）。行レンジに重なる最初のブロック、重ならなければ
 * 同じ側で直前のブロック。直前も無ければ -1（文書の先頭）。
 * @param {RenderedBlock[]} blocks
 * @param {any} comment
 * @returns {number}
 */
function renderedBlockFor(blocks, comment) {
  const start = Number(comment.start_line);
  const end = Number(comment.end_line ?? comment.start_line);
  const overlapping = blocks.findIndex(
    (block) => block.side === comment.side && block.start <= end && start <= block.end,
  );
  if (overlapping >= 0) {
    return overlapping;
  }
  let previous = -1;
  blocks.forEach((block, index) => {
    if (block.side === comment.side && block.end < start) {
      previous = index;
    }
  });
  return previous;
}

/**
 * 描画表示でのコメントの置き場（R-RENDER）。`byBlock` はブロックの添字ごとの札、`top` は
 * 文書の先頭に出すもの、`floating` はファイル全体のコメント。
 * @param {RenderedBlock[]} blocks
 * @param {any[]} comments
 * @returns {{ byBlock: Map<number, any[]>, top: any[], floating: any[] }}
 */
export function placeRenderedComments(blocks, comments) {
  /** @type {Map<number, any[]>} */
  const byBlock = new Map();
  /** @type {any[]} */
  const top = [];
  /** @type {any[]} */
  const floating = [];
  for (const comment of comments) {
    if (!hasLines(comment)) {
      floating.push(comment);
      continue;
    }
    const index = renderedBlockFor(blocks, comment);
    if (index < 0) {
      top.push(comment);
      continue;
    }
    const list = byBlock.get(index) || [];
    list.push(comment);
    byBlock.set(index, list);
  }
  return { byBlock, top, floating };
}

/**
 * ファイルを表示していない形の、ファイルの表示の状態。呼ぶたびに新しい入れ物を返す。
 * @param {{ editor: any, selection: any } | null} [keep] 残す入力欄と選択。省略すると閉じる
 */
export function clearedFileView(keep = null) {
  return {
    rows: [],
    display: [],
    displayFileId: null,
    threads: { byLine: new Map(), floating: [] },
    commented: new Set(),
    stops: [],
    skipRanges: new Map(),
    binary: false,
    loading: false,
    renderInfo: null,
    rendered: null,
    renderedActive: false,
    renderLoading: false,
    renderFailure: null,
    renderedThreads: { byBlock: new Map(), top: [], floating: [] },
    renderedStops: [],
    editor: keep ? keep.editor : null,
    selection: keep ? keep.selection : null,
  };
}

/**
 * 描画表示のブロックの `+` で入力欄を開く対象のブロック。開けなければ null。
 * @param {{ blocks: RenderedBlock[] } | null} rendered
 * @param {number} index
 * @param {{ submitted: boolean, loading: boolean }} status loading はファイルか描画の取得中
 * @returns {RenderedBlock | null}
 */
export function commentableBlock(rendered, index, status) {
  if (!rendered || status.submitted || status.loading) {
    return null;
  }
  return rendered.blocks[index] ?? null;
}

/**
 * 送った時点の入力欄の中身。入力欄そのもの（同じ入力欄か見分ける）と、本文・suggestion・その切り替え。
 * @typedef {{ editor: object, body: string, suggestion: string, suggestionOn: boolean }} SentEditor
 */

/**
 * 送った時点の入力欄の中身を写す。入力欄が無ければ null。
 * @param {{ body: string, suggestion: string, suggestionOn: boolean } | null} editor
 * @returns {SentEditor | null}
 */
export function sentEditor(editor) {
  return editor
    ? { editor, body: editor.body, suggestion: editor.suggestion, suggestionOn: editor.suggestionOn }
    : null;
}

/**
 * 保存の応答が届いたときに入力欄を閉じるか。送った入力欄がまだ開いていて、送った後に何も書き換えて
 * いないときだけ閉じる（書き換えた内容を消さない）。
 * @param {SentEditor | null} sent
 * @param {{ body: string, suggestion: string, suggestionOn: boolean } | null} current
 * @returns {boolean}
 */
export function closesAfterSave(sent, current) {
  return (
    sent !== null &&
    current === sent.editor &&
    current.body === sent.body &&
    current.suggestion === sent.suggestion &&
    current.suggestionOn === sent.suggestionOn
  );
}

/**
 * ファイルヘッダの下に同じ札で出すコメント。ソース表示では、ファイル全体のコメントと表示行に
 * 見つからない（折りたたみの中の）コメント（placeThreads の floating）。描画表示では、そのうち
 * 描画表示が自分で描くもの（ブロックの直下と文書の先頭に置くもの）を除く。札を描かない描画
 * （画像）では何も除かない。どのコメントも、どこかには必ず出す。
 * @param {any[]} floating ソース表示の置き場（placeThreads）の floating
 * @param {{ kind: string, blocks: RenderedBlock[] } | null} rendered 見ている描画表示。ソース表示なら null
 * @returns {any[]}
 */
export function headerComments(floating, rendered) {
  if (!rendered || rendered.kind !== "document") {
    return floating;
  }
  const placed = placeRenderedComments(rendered.blocks, floating);
  const drawn = new Set([...placed.top, ...[...placed.byBlock.values()].flat()]);
  return floating.filter((comment) => !drawn.has(comment));
}

/**
 * 描画表示で止まる場所（R-NAV）。変更の印の付いたブロックと、コメントの札の位置。
 * 文書の先頭の札は -1。昇順。
 * @param {RenderedBlock[]} blocks
 * @param {any[]} comments
 * @param {ReturnType<typeof placeRenderedComments>} [placement]
 * @returns {number[]}
 */
export function renderedStops(blocks, comments, placement) {
  /** @type {Set<number>} */
  const stops = new Set();
  blocks.forEach((block, index) => {
    if (block.mark !== "unchanged") {
      stops.add(index);
    }
  });
  const placed = placement ?? placeRenderedComments(blocks, comments);
  for (const index of placed.byBlock.keys()) {
    stops.add(index);
  }
  if (placed.top.length > 0) {
    stops.add(-1);
  }
  return [...stops].sort((left, right) => left - right);
}

/**
 * 描画表示で見ているファイルの、行を指定した移動の行き先（R-RENDER）。その行を含むブロックへ移る。
 * 含むブロックが無ければ block は -1（移らない）。ブロックを持たない描画（画像）には行の行き先が
 * 無いので、ソース表示で移る。
 * @param {RenderedBlock[]} blocks
 * @param {{ side: string, line: number }} jump
 * @returns {{ view: "rendered", block: number } | { view: "source" }}
 */
export function renderedLineJump(blocks, jump) {
  if (blocks.length === 0) {
    return { view: "source" };
  }
  const block = blocks.findIndex(
    (candidate) => candidate.side === jump.side && candidate.start <= jump.line && jump.line <= candidate.end,
  );
  return { view: "rendered", block };
}

/**
 * レビュー全体の件数と増減を集計する。
 * @param {any} review
 * @returns {{ files: number, groups: number, add: number, del: number }}
 */
function reviewStats(review) {
  let files = 0;
  let add = 0;
  let del = 0;
  const groups = (review && review.groups) || [];
  for (const group of groups) {
    for (const file of group.files || []) {
      files += 1;
      add += file.add;
      del += file.del;
    }
  }
  return { files, groups: groups.length, add, del };
}

/**
 * ヘッダに出す meta の項目。manifest の meta を先に、集計値は最後に置く。増減の項目は、追加と削除を
 * 色分けできるよう数も持つ。
 * @typedef {{ label: string, value: string, stat?: boolean, counts?: { add: number, del: number } }} MetaItem
 * @param {any} review
 * @returns {MetaItem[]}
 */
export function metaItems(review) {
  /** @type {MetaItem[]} */
  const items = [];
  const meta = review && review.meta;
  if (typeof meta === "string") {
    if (meta !== "") {
      items.push({ label: "", value: meta });
    }
  } else if (meta && typeof meta === "object" && !Array.isArray(meta)) {
    for (const [label, value] of Object.entries(meta)) {
      if (value === null || value === undefined || value === "") {
        continue;
      }
      const text = typeof value === "string" ? value : JSON.stringify(value);
      if (text !== undefined) {
        items.push({ label, value: text });
      }
    }
  }
  const stats = reviewStats(review);
  items.push({ label: "Files", value: String(stats.files), stat: true });
  if (stats.groups > 0) {
    items.push({ label: "Groups", value: String(stats.groups), stat: true });
  }
  items.push({
    label: "Changes",
    value: `+${stats.add} −${stats.del}`,
    stat: true,
    counts: { add: stats.add, del: stats.del },
  });
  return items;
}

/**
 * テーマの画面での呼び名。並びがアイコン操作で巡回する順。
 * @type {Record<string, string>}
 */
export const THEME_LABELS = {
  auto: "Auto",
  light: "light",
  dark: "dark",
  "solarized-light": "solarized light",
  "solarized-dark": "solarized dark",
};

/** テーマの巡回順。 */
const THEMES = Object.keys(THEME_LABELS);

/**
 * アイコン操作のたびに次のテーマへ進む。
 * @param {string} theme
 * @returns {string}
 */
export function nextTheme(theme) {
  const index = THEMES.indexOf(theme);
  return THEMES[(index + 1) % THEMES.length];
}

/**
 * auto のときだけシステムの配色に従い、それ以外は指定のプリセット。
 * @param {string} theme
 * @param {boolean} prefersDark
 * @returns {string}
 */
export function resolveTheme(theme, prefersDark) {
  if (theme === "auto") {
    return prefersDark ? "dark" : "light";
  }
  return theme;
}

/**
 * @param {string} resolvedTheme
 * @returns {boolean}
 */
export function isDarkTheme(resolvedTheme) {
  return resolvedTheme === "dark" || resolvedTheme === "solarized-dark";
}

/**
 * 表示行が、指定した側の行番号を指すか。表示を組み直してもエディタを
 * 開いた行へ対応付けられるよう、表示行 index ではなく論理行で照合する。
 * @param {DisplayLine} line
 * @param {string} side
 * @param {number} number
 * @returns {boolean}
 */
export function lineHasAnchor(line, side, number) {
  const target = side === "old" ? line.oldLine : line.newLine;
  return target !== null && Number(target.number) === number;
}

/**
 * その側の行番号 line を畳んでいる折りたたみの行の位置。畳まれていなければ -1。折りたたみが隠すのは、
 * 前の行と後ろの行の、その側の行番号の間の行（後ろに行が無ければ前の行より後の全部）。
 * @param {{ kind: string, old?: { number: number | string } | null, new?: { number: number | string } | null }[]} rows
 * @param {"old" | "new"} side
 * @param {number} line
 * @returns {number}
 */
export function skipHidingLine(rows, side, line) {
  /** @param {number} index @param {number} step */
  const neighbour = (index, step) => {
    for (let at = index + step; at >= 0 && at < rows.length; at += step) {
      const row = rows[at];
      if (row.kind === "skip") {
        return null;
      }
      const number = row[side]?.number;
      if (number !== undefined && number !== null) {
        return Number(number);
      }
    }
    return null;
  };
  return rows.findIndex((row, index) => {
    if (row.kind !== "skip") {
      return false;
    }
    const before = neighbour(index, -1) ?? 0;
    const after = neighbour(index, 1) ?? Infinity;
    return before < line && line < after;
  });
}

/**
 * 行にコメントを付けるときの既定の側。新側があれば新側、無ければ旧側。
 * @param {DisplayLine} line
 * @returns {{ side: "old" | "new", number: number } | null}
 */
export function lineAnchor(line) {
  if (line.newLine) {
    return { side: "new", number: Number(line.newLine.number) };
  }
  if (line.oldLine) {
    return { side: "old", number: Number(line.oldLine.number) };
  }
  return null;
}

/**
 * コメントの入口（`+`）を出す側。既定は行の側で、2 列表示の書き換え行は旧新の両側に
 * 出す。書き換え行の旧側は削除された行なので、そこにもコメントを付けられる
 * （`R-COMMENT`）。1 列表示では書き換えが旧の塊と新の塊に分かれるので、両側になる行は
 * 現れない。
 * @param {DisplayLine} line
 * @returns {("old" | "new")[]}
 */
export function plusSides(line) {
  if (line.kind === "replace" && line.oldLine && line.newLine) {
    return ["old", "new"];
  }
  const anchor = lineAnchor(line);
  return anchor ? [anchor.side] : [];
}

/** @typedef {{ entry: string | null, width: number, left: number }} HorizontalState */
/**
 * @param {HorizontalState} previous
 * @param {string | null} entry
 * @returns {HorizontalState}
 */
export function horizontalEntry(previous, entry) {
  return previous.entry === entry ? previous : { entry, width: 0, left: 0 };
}

/**
 * @param {HorizontalState} previous
 * @param {number} measured
 * @param {number} viewport
 * @param {boolean} [reset]
 * @returns {HorizontalState}
 */
export function measureHorizontal(previous, measured, viewport, reset = false) {
  const width = reset ? measured : Math.max(previous.width, measured);
  return { ...previous, width, left: Math.max(0, Math.min(previous.left, width - viewport)) };
}

/**
 * 表示中の行のうち、指定した側の行番号の集合。折りたたみの中の行は含まない。
 * @param {DisplayLine[]} display
 * @param {string} side
 * @returns {Set<number>}
 */
export function shownLineNumbers(display, side) {
  /** @type {Set<number>} */
  const numbers = new Set();
  for (const line of display) {
    const target = side === "old" ? line.oldLine : line.newLine;
    if (target) {
      numbers.add(Number(target.number));
    }
  }
  return numbers;
}

/**
 * @typedef {{ side: string, start: number, end: number, anchor: number }} LineSelection
 */

/**
 * 狭い画面で行番号をタップしたときの次の選択（R-NARROW）。選択が無ければその 1 行。
 * 1 行の選択があり、同じ側で表示中の連続した別の行なら 2 行を両端とする範囲。同じ行の
 * 再タップは解除。それ以外（反対側、折りたたみをまたぐ行、範囲があるときの 3 つ目）は
 * その 1 行の新しい選択。
 * @param {LineSelection | null} selection
 * @param {{ side: string, number: number }} tap
 * @param {Set<number>} shown タップした側で表示中の行番号
 * @returns {LineSelection | null}
 */
export function tapSelection(selection, tap, shown) {
  const single = { side: tap.side, start: tap.number, end: tap.number, anchor: tap.number };
  if (!selection || selection.side !== tap.side || selection.start !== selection.end) {
    return single;
  }
  const anchor = selection.anchor;
  if (anchor === tap.number) {
    return null;
  }
  const start = Math.min(anchor, tap.number);
  const end = Math.max(anchor, tap.number);
  for (let number = start; number <= end; number += 1) {
    if (!shown.has(number)) {
      return single;
    }
  }
  return { side: tap.side, start, end, anchor };
}

/**
 * 描画に使う表示モードと折返し（R-NARROW）。狭い画面では常に 1 列で、折返しは狭い画面用の
 * 値。広い画面では覚えている値をそのまま使うので、狭い画面から戻れば元に戻る。
 * @param {{ narrow: boolean, mode: "unified" | "split", wrap: boolean, narrowWrap: boolean }} settings
 * @returns {{ mode: "unified" | "split", wrap: boolean }}
 */
export function effectiveDisplay(settings) {
  if (settings.narrow) {
    return { mode: "unified", wrap: settings.narrowWrap };
  }
  return { mode: settings.mode, wrap: settings.wrap };
}

/**
 * submit の確認に出す、まだ渡していない件数の注意（R-SUBMIT）。往復していないレビューと、
 * 未渡しが無いときは出さない。submit は止めない。
 * @param {import("./conversation-model.js").AgentState | null} agent
 * @returns {string | null}
 */
export function unhandedNotice(agent) {
  // 確認の件数は、一度でも kemi wait が呼ばれたレビューでだけ出す（R-SUBMIT）。
  if (!agent || !agent.called || agent.unhanded === 0) {
    return null;
  }
  const one = agent.unhanded === 1;
  return `${countLabel(agent.unhanded, "item")} not handed to the agent yet (comments, replies, and messages). ${one ? "It is" : "They are"} still included in the result.`;
}

/** 左のペイン（ファイルツリー、説明の目次、ページのツリー）の幅の下限（px）。 */
const SIDE_PANE_MIN_WIDTH = 200;
/** 左のペインの幅の上限（px）。レイアウトの半分のほうが狭ければそちら。 */
const SIDE_PANE_MAX_WIDTH = 640;
/** 境界にフォーカスして矢印キーを押したときに動かす幅（px）。 */
const SIDE_PANE_KEY_STEP = 20;

/**
 * 左のペインの、幅を覚えていないときの幅（px）。ファイルツリーはパスを読むので、目次より広く取る。
 * @param {"explanation" | "code" | "page"} view
 * @returns {number}
 */
export function sidePaneDefaultWidth(view) {
  return view === "explanation" ? 260 : 286;
}

/**
 * 左のペインの幅を、下限と上限（レイアウトの半分まで）の間に収める。
 * @param {number} width
 * @param {number} layoutWidth
 * @returns {number}
 */
export function clampSidePaneWidth(width, layoutWidth) {
  const maximum = Math.max(SIDE_PANE_MIN_WIDTH, Math.min(SIDE_PANE_MAX_WIDTH, layoutWidth / 2));
  return Math.max(SIDE_PANE_MIN_WIDTH, Math.min(maximum, width));
}

/**
 * 境界でキーを押したときの左のペインの幅。幅を変えないキーなら null。
 * @param {string} key
 * @param {number} width
 * @param {number} layoutWidth
 * @returns {number | null}
 */
export function sidePaneKeyWidth(key, width, layoutWidth) {
  /** @type {Record<string, number>} */
  const targets = {
    Home: 0,
    End: Infinity,
    ArrowLeft: width - SIDE_PANE_KEY_STEP,
    ArrowRight: width + SIDE_PANE_KEY_STEP,
  };
  const target = targets[key];
  return target === undefined ? null : clampSidePaneWidth(target, layoutWidth);
}

/**
 * 右の列（コードの面）の境界でキーを押したときの幅。列は右端にあるので、左の矢印で広がる。幅を変えないキーなら null。
 * @param {string} key
 * @param {number} width
 * @param {number} min
 * @param {number} max
 * @returns {number | null}
 */
export function rightColumnKeyWidth(key, width, min, max) {
  /** @type {Record<string, number>} */
  const targets = {
    Home: min,
    End: max,
    ArrowLeft: width + SIDE_PANE_KEY_STEP,
    ArrowRight: width - SIDE_PANE_KEY_STEP,
  };
  const target = targets[key];
  return target === undefined ? null : Math.min(max, Math.max(min, target));
}

/**
 * 重さの合計に上限がある、最近使った順の入れ物。入れて合計が上限を超えたら、使ったのが古いものから捨てる。
 * get は使ったことに数え、has は数えない。kept が返す鍵、hold している鍵、使ったのが新しい方から recent 個
 * （いま入れた鍵を含む）は捨てない（そのために上限を超えたままになることがある）。
 * @template K, V
 */
export class RecentCache {
  /** @type {Map<K, V>} */
  #entries = new Map();
  /** @type {Map<K, number>} */
  #weights = new Map();
  /** @type {Map<K, number>} */
  #holds = new Map();
  #total = 0;

  /**
   * @param {number} limit 重さの合計の上限
   * @param {(value: V) => number} weigh
   * @param {() => Iterable<K>} [kept] 捨てない鍵。上限を超えたときに 1 回だけ呼ぶ
   * @param {number} [recent] 使ったのが新しい方から、重さによらず残す数（1 以上）
   */
  constructor(limit, weigh, kept = () => [], recent = 1) {
    this.limit = limit;
    this.weigh = weigh;
    this.kept = kept;
    this.recent = Math.max(1, recent);
  }

  get size() {
    return this.#entries.size;
  }

  /** @param {K} key */
  has(key) {
    return this.#entries.has(key);
  }

  /**
   * @param {K} key
   * @returns {V | undefined}
   */
  get(key) {
    if (!this.#entries.has(key)) {
      return undefined;
    }
    const value = /** @type {V} */ (this.#entries.get(key));
    this.#entries.delete(key);
    this.#entries.set(key, value);
    return value;
  }

  /**
   * @param {K} key
   * @param {V} value
   */
  set(key, value) {
    this.#remove(key);
    const weight = this.weigh(value);
    this.#entries.set(key, value);
    this.#weights.set(key, weight);
    this.#total += weight;
    if (this.#total <= this.limit) {
      return this;
    }
    const keep = new Set(this.kept());
    const order = [...this.#entries.keys()];
    for (const old of order.slice(0, Math.max(0, order.length - this.recent))) {
      if (this.#total <= this.limit) {
        break;
      }
      if (!this.#holds.has(old) && !keep.has(old)) {
        this.#remove(old);
      }
    }
    return this;
  }

  keys() {
    return this.#entries.keys();
  }

  clear() {
    this.#entries.clear();
    this.#weights.clear();
    this.#total = 0;
  }

  /**
   * 返した関数を呼ぶまで、鍵の値を捨てない。取得の途中で、終わったら同じ鍵へ書き戻す操作が使う。
   * @param {K} key
   * @returns {() => void}
   */
  hold(key) {
    this.#holds.set(key, (this.#holds.get(key) ?? 0) + 1);
    let released = false;
    return () => {
      if (released) {
        return;
      }
      released = true;
      const count = (this.#holds.get(key) ?? 1) - 1;
      if (count > 0) {
        this.#holds.set(key, count);
      } else {
        this.#holds.delete(key);
      }
    };
  }

  /** @param {K} key */
  #remove(key) {
    if (this.#entries.delete(key)) {
      this.#total -= this.#weights.get(key) ?? 0;
      this.#weights.delete(key);
    }
  }
}
