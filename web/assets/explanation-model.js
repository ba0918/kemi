// @ts-check

/**
 * @param {string} base
 * @param {string|null} code
 */
export function freshness(base, code) {
  if (code === null) {
    return "pending";
  }
  return base === code ? "matching" : "different";
}

/**
 * @param {any} reference
 * @param {any} review
 * @param {string|null} token
 * @param {any} [data]
 */
export function resolveCodeReference(reference, review, token, data) {
  const unavailable = (/** @type {string} */ reason) => ({ entry: null, reason });
  if (!review || !token || review.diff_display_version !== token) {
    return unavailable("This unit has not been loaded for this display version.");
  }
  if ((review.unit ?? null) !== reference.unit) {
    return unavailable("This group unit has not been loaded.");
  }
  const entries = review.groups.flatMap((/** @type {any} */ group) =>
    group.files
      .filter(
        (/** @type {any} */ file) =>
          group.id === reference.group_id && file.path === reference.path,
      )
      .map((/** @type {any} */ file) => ({ group, file })),
  );
  if (entries.length !== 1) {
    return unavailable(
      entries.length ? "The target is ambiguous." : "The target is absent from this list.",
    );
  }
  const entry = entries[0];
  const present =
    entry.file[`${reference.side}_present`] ??
    (reference.side === "old" ? entry.file.status !== "add" : entry.file.status !== "delete");
  if (!present) {
    return unavailable("The requested side is absent.");
  }
  if (reference.start_line !== null) {
    if (data?.binary || data?.content_skipped) {
      return unavailable(UNREADABLE_LINES);
    }
    // 行数を先に数えない入力（コミットの範囲・作業ツリー・ステージ）では行数が null。null は理由にせず、
    // 範囲は内容を読んでから確かめる（R-EXPLANATION-LINES）。
    const total = data?.[`${reference.side}_total`] ?? entry.file[`${reference.side}_lines`];
    if (Number.isInteger(total) && reference.end_line > total) {
      return unavailable(MISSING_LINES);
    }
  }
  return { entry, reason: null };
}

/** 行を読めないエントリ（バイナリ・内容を省いたファイル）を指す行参照の理由。 */
export const UNREADABLE_LINES = "The line count is unknown or this content cannot be loaded.";
/** 範囲がいまの行数を超える行参照の理由。 */
export const MISSING_LINES = "The requested lines are no longer present.";

/** サーバが行を返せない理由を、画面の一覧で解決できないときと同じ言い方にする。 */
/** @type {Record<string, string>} */
const SERVER_LINES_REASONS = {
  "referenced content cannot be read": UNREADABLE_LINES,
  "line range is outside this display version": MISSING_LINES,
  "referenced side is absent": "The requested side is absent.",
};

/**
 * いまの行を読めなかったときに画面に出す理由。
 * @param {unknown} error
 */
export function linesFailureReason(error) {
  const message = error instanceof Error ? error.message : String(error);
  return SERVER_LINES_REASONS[message] ?? message;
}

/**
 * いまの行を読めなかった結果を控えてよいか。断られた応答（4xx）は同じ読み込みの間は同じ理由で
 * 断られるので控える。通信の失敗やサーバの失敗は一時のことがあるので、次に頼み直す。
 * @param {unknown} error
 */
export function keepsLinesFailure(error) {
  const status = /** @type {{status?: unknown}} */ (error)?.status;
  return typeof status === "number" && status >= 400 && status < 500;
}

/**
 * 参照で移る前に、いまの行を読み直すか。行数が分かっていれば、範囲は解決のときに確かめてある。
 * 行数が分からなければ、表示のときに読めていても、移る時点の内容で範囲を確かめる（R-EXPLANATION-LINES）。
 * @param {{start_line: number|null}} reference
 * @param {unknown} total
 */
export function readsLinesAtMove(reference, total) {
  return reference.start_line !== null && !Number.isInteger(total);
}

/** 抜粋の保存した行を畳む境目（R-EXPLANATION-CODE-PANEL）。これを超えたら最初と最後だけを残す。 */
const FOLD_LIMIT = 14;
const FOLD_HEAD = 8;
const FOLD_TAIL = 4;

/**
 * 抜粋に出す行。14 行を超えたら最初の 8 行と最後の 4 行を残し、間の行の数を hidden に返す。
 * @template T
 * @param {T[]} lines
 * @returns {{head: T[], hidden: number, tail: T[]}}
 */
export function foldSavedLines(lines) {
  if (lines.length <= FOLD_LIMIT) {
    return { head: lines, hidden: 0, tail: [] };
  }
  return {
    head: lines.slice(0, FOLD_HEAD),
    hidden: lines.length - FOLD_HEAD - FOLD_TAIL,
    tail: lines.slice(lines.length - FOLD_TAIL),
  };
}

/** @typedef {import('./content-types.js').SavedLine} SavedLine */

/**
 * 保存した行といまの行が同じか。行の数と、各行の種類・旧側と新側の行番号・本文をすべて比べる。
 * @param {SavedLine[]} saved
 * @param {SavedLine[]} current
 */
export function sameSavedLines(saved, current) {
  return (
    saved.length === current.length &&
    saved.every(
      (line, index) =>
        line.kind === current[index].kind &&
        line.old_line === current[index].old_line &&
        line.new_line === current[index].new_line &&
        line.text === current[index].text,
    )
  );
}

/**
 * @param {unknown} value
 * @returns {string}
 */
function canonical(value) {
  if (Array.isArray(value)) {
    return `[${value.map(canonical).join(",")}]`;
  }
  if (value !== null && typeof value === "object") {
    const record = /** @type {Record<string, unknown>} */ (value);
    const fields = Object.keys(value)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${canonical(record[key])}`);
    return `{${fields.join(",")}}`;
  }
  return JSON.stringify(value);
}

/**
 * @param {any[]} comments
 * @param {number} revision
 * @param {any} block
 */
export function commentsForBlock(comments, revision, block) {
  return comments.filter(
    (comment) =>
      comment.target_type === "explanation" &&
      comment.explanation.block_id === block.id &&
      (comment.explanation.revision === revision ||
        canonical(comment.explanation.quote.block) === canonical(block)),
  );
}

/**
 * 目次の節ごとのコメント数。読んでいる版でブロックのそばに出すコメントと同じ集合を数える。
 * @param {any[]} comments
 * @param {{revision:number,sections:{id:string,blocks:any[]}[]}} version
 * @returns {Map<string,number>}
 */
export function sectionCommentCounts(comments, version) {
  return new Map(
    version.sections.map((section) => [
      section.id,
      section.blocks.reduce(
        (sum, block) => sum + commentsForBlock(comments, version.revision, block).length,
        0,
      ),
    ]),
  );
}

/** サーバと同じ上限。選んだ文字を UTF-8 で数える。 */
const MAX_SELECTION_BYTES = 65_536;

/** @param {string} text */
export function selectionTooLong(text) {
  return new TextEncoder().encode(text).length > MAX_SELECTION_BYTES;
}

/**
 * 表示上の文字列の [start, end) を、何番目の一致かで表す。一致は開始位置の早い順に数え、重なる一致も数える。
 * @param {string} text
 * @param {number} start
 * @param {number} end
 * @returns {{text:string,occurrence:number}}
 */
export function selectionAt(text, start, end) {
  const needle = text.slice(start, end);
  let occurrence = 0;
  for (let at = text.indexOf(needle); at !== -1 && at < start; at = text.indexOf(needle, at + 1)) {
    occurrence++;
  }
  return { text: needle, occurrence };
}

/**
 * 保存した選択を、表示上の文字列の occurrence 番目の一致として戻す。無ければ null。
 * @param {string} text
 * @param {{text:string,occurrence:number}} selection
 * @returns {{start:number,end:number}|null}
 */
export function locateSelection(text, selection) {
  if (!selection.text) {
    return null;
  }
  let at = -1;
  for (let seen = 0; seen <= selection.occurrence; seen++) {
    at = text.indexOf(selection.text, at + 1);
    if (at === -1) {
      return null;
    }
  }
  return { start: at, end: at + selection.text.length };
}

/**
 * DOM の Node に相当する最小の形。node のテストで同じ関数を使うため、document に依存させない。
 * @typedef {{nodeType:number,nodeValue:string|null,childNodes:ArrayLike<ReadingNode>}} ReadingNode
 */

/**
 * 根の中の文字を文書順に辿る。skip が真を返す要素（画面が後から入れた札・入力欄）の中には入らない。
 * visit が true を返したら止める。
 * @param {ReadingNode} root
 * @param {(node:ReadingNode)=>boolean} skip
 * @param {(node:ReadingNode, before:number)=>boolean|void} visit 文字のノードと、その前までの文字数
 */
function walkReading(root, skip, visit) {
  let count = 0;
  /**
   * @param {ReadingNode} node
   * @returns {boolean}
   */
  const step = (node) => {
    if (node.nodeType === 3) {
      if (visit(node, count)) {
        return true;
      }
      count += (node.nodeValue ?? "").length;
      return false;
    }
    if (node !== root && skip(node)) {
      return false;
    }
    for (const child of Array.from(node.childNodes)) {
      if (step(child)) {
        return true;
      }
    }
    return false;
  };
  step(root);
  return count;
}

/**
 * @param {ReadingNode} root
 * @param {(node:ReadingNode)=>boolean} skip
 */
export function readingText(root, skip) {
  let text = "";
  walkReading(root, skip, (node) => {
    text += node.nodeValue ?? "";
  });
  return text;
}

/**
 * Range の端（container, offset）を表示上の文字列の位置にする。根の中に無い・飛ばす要素の中なら null。
 * @param {ReadingNode} root
 * @param {ReadingNode} container
 * @param {number} offset
 * @param {(node:ReadingNode)=>boolean} skip
 * @returns {number|null}
 */
export function readingOffset(root, container, offset, skip) {
  let count = 0;
  /** @type {number|null} */
  let found = null;
  /**
   * @param {ReadingNode} node
   * @returns {boolean} 見つけたら true
   */
  const step = (node) => {
    if (node.nodeType === 3 && node !== container) {
      count += (node.nodeValue ?? "").length;
      return false;
    }
    if (node !== root && skip(node)) {
      return false;
    }
    if (node === container) {
      if (node.nodeType === 3) {
        found = count + offset;
        return true;
      }
      // 要素の端は offset 番目の子の前。
      const children = Array.from(node.childNodes);
      for (let index = 0; index < children.length && index < offset; index++) {
        step(children[index]);
      }
      found = count;
      return true;
    }
    for (const child of Array.from(node.childNodes)) {
      if (step(child)) {
        return true;
      }
    }
    return false;
  };
  step(root);
  return found;
}

/**
 * 表示上の文字列の位置を、文字のノードと位置に戻す。境目では start は次のノードの先頭、end は前のノードの末尾を選ぶ。
 * @param {ReadingNode} root
 * @param {number} index
 * @param {(node:ReadingNode)=>boolean} skip
 * @param {'start'|'end'} bias
 * @returns {{node:ReadingNode,offset:number}|null}
 */
export function readingPoint(root, index, skip, bias) {
  /** @type {{node:ReadingNode,offset:number}|null} */
  let found = null;
  walkReading(root, skip, (node, before) => {
    const length = (node.nodeValue ?? "").length;
    const inside = bias === "start" ? index < before + length : index <= before + length;
    if (inside) {
      if (index >= before) {
        found = { node, offset: index - before };
      }
      return true;
    }
  });
  if (!found && bias === "start") {
    // 末尾の位置は最後の文字のノードの末尾。
    /** @type {{node:ReadingNode,offset:number}|null} */
    let last = null;
    const total = walkReading(root, skip, (node, before) => {
      last = { node, offset: index - before };
    });
    if (index === total && last) {
      found = last;
    }
  }
  return found;
}

/**
 * 画面が節・見出し・目次の数・ブロック・Markdown 見出しに付ける DOM の id。
 * 説明の ID に使えない ':' で区切る。'-' でつなぐと 'intro' の見出しと 'title-intro' の節のように別の ID の組で重なる。
 * @param {'section'|'section-title'|'toc-count'|'block'|'heading'} kind
 * @param {...(string|number)} parts
 */
export function explanationElementId(kind, ...parts) {
  return ["explanation", kind, ...parts].join(":");
}

/**
 * 目次の項目の説明として読む節のコメント数。0 件の節は何も読ませない。
 * @param {number} count
 */
export function commentCountDescription(count) {
  if (count === 0) {
    return "";
  }
  return `${count} ${count === 1 ? "comment" : "comments"}`;
}

/**
 * 目次で読み位置を示す項目。読み位置（threshold）より上に頭がある見出しのうち最後のもの。
 * 一番下まで読んだときは最後の見出しにする。最後の節が短いと、その頭が読み位置まで上がらないため。
 * 目次で選んだ項目（chosen）は、その見出しが画面（top から bottom の間）にある間は選んだままにする。短い文書で
 * 途中の項目を選ぶと一番下まで動くので、上の決め方だけでは選んだのと違う項目になる。
 * @param {number[]} tops 見出しの頭の位置（文書の順）
 * @param {{ top: number, threshold: number, bottom: number, atEnd: boolean, chosen: number | null }} view
 * @returns {number}
 */
export function currentContentsIndex(tops, view) {
  const chosenTop = view.chosen === null ? undefined : tops[view.chosen];
  if (view.chosen !== null && chosenTop !== undefined && chosenTop >= view.top - 1 && chosenTop < view.bottom) {
    return view.chosen;
  }
  if (view.atEnd && tops.length > 0) {
    return tops.length - 1;
  }
  let current = 0;
  tops.forEach((top, index) => {
    if (top <= view.threshold) {
      current = index;
    }
  });
  return current;
}

/**
 * 説明の版を開いた後に残す更新通知。開いた版とそれより古い版の通知は消し、開く間に届いた新しい版の
 * 通知は残す（消すと、次の更新まで新しい版を画面から開けない）。
 * @template {{ revision: number }} T
 * @param {T | null} notification
 * @param {number} opened 開いた版
 * @returns {T | null}
 */
export function notificationAfterOpening(notification, opened) {
  return notification && notification.revision > opened ? notification : null;
}
