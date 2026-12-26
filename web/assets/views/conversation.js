// @ts-check
// 会話パネル（R-VIEW、agent-channel.md）: 畳んだ帯と開いたパネルの切り替え、一覧（発言と
// スレッドの項目、絞り込み）と、開いたスレッド（対象の行、本文・suggestion・返信と操作）。
// エージェントの状態と「Hand to agent」の中身は agent-state.js が描く。
// 書く欄（全体への発言と返信）は index.html に 1 つずつあり、ここでは作り直さない。届いた
// 通知で描き直しても、書きかけ・カーソル・変換中の文字が残る。

import { renderColumn } from "./code-panel.js";
import { actions } from "../actions.js";
import { contentView, partView } from './parts.js';
import { explanationReferences } from './explanation.js';
import { renderAgentState } from "./agent-state.js";
import { button, dom, el, focusKeyWithin, restoreFocusKey, textEl } from "../dom.js";
import {
  commitGroups,
  conversationShown,
  currentEntry,
  entryOfComment,
  fileCacheKey,
  isShowingFile,
  state,
} from "../state.js";
import {
  commentLabel,
  hasLines,
  pageCommentElsewhere,
  replyCountLabel,
  threadContextLines,
  unitLabel,
} from "../model.js";
import {
  authorLabel,
  conversationItems,
  describeComment,
  filterConversation,
  firstLine,
  followsNewest,
  handLineState,
  keepReaderState,
  otherThreadNews,
  pruneReaderStates,
  readerState,
  threadChip,
} from "../conversation-model.js";

/**
 * 会話パネルを描き直しても残す読み手の状態。ページを開いている間だけ持ち、消えた書き込みの分は描くたびに捨てる。
 * @type {import("../conversation-model.js").ReaderStates}
 */
const readerStates = new Map();

/** 開いたスレッドに見せる、対象の行の前後の行数。 */
const CONTEXT_LINES = 2;

/**
 * 会話パネルを今の状態に合わせる。畳んでいる間（狭い画面でシートを閉じている間）は中身を
 * 描かない。並びの位置は、`toEnd` のときだけ一番下へ送り、それ以外は動かさない。
 * @param {{ toEnd?: boolean }} [options]
 */
export function renderConversation(options = {}) {
  // ページへのコメントの印とページのツリーの数は、会話の中身が変わるたびに合わせる（`--live` のときだけ働く）。
  actions.pageCommentsChanged();
  const shown = conversationShown();
  dom.conversation.dataset.open = String(shown);
  renderColumn();
  dom.conversation.style.setProperty("--cv-width", `${state.conversation.width}px`);
  dom.btnComments.setAttribute("aria-expanded", String(shown));
  renderAgentState();
  if (!shown) {
    return;
  }
  pruneReaderStates(readerStates, postIds());
  const comment = openThreadComment();
  dom.cvList.hidden = comment !== null;
  dom.cvThread.hidden = comment === null;
  dom.cvCompose.hidden = state.submitted;
  dom.cvReply.hidden = state.submitted;
  // 渡す操作は、見えている書く欄の操作の並びに置く（要素は 1 つ。移すだけで作り直さない）。
  const row = comment ? dom.cvReplyActions : dom.cvComposeActions;
  if (dom.btnHand.parentElement !== row) {
    row.prepend(dom.btnHand);
    row.after(dom.handNote);
  }
  if (comment) {
    renderThread(comment, options);
  } else {
    renderList(options);
  }
}

/** いまある書き込み（コメント・返信・発言）の id。 */
function postIds() {
  const ids = new Set(state.messages.map((/** @type {any} */ message) => message.id));
  for (const comment of state.allComments) {
    ids.add(comment.id);
    for (const reply of comment.replies || []) {
      ids.add(reply.id);
    }
  }
  return ids;
}

/**
 * 書き込みの中の 1 つのパーツの、描き直しても残す読み手の状態の読み書き。
 * @param {string} id 書き込みの id
 * @param {string} key 書き込みの id とパーツの位置
 * @returns {import('./parts.js').ReaderKeep}
 */
function keeper(id, key) {
  return {
    read: (sign) => readerState(readerStates, key, sign),
    write: (sign, value) => keepReaderState(readerStates, key, id, sign, value),
  };
}

/** 開いているスレッドのコメント。消えていれば null（一覧を出す）。 */
function openThreadComment() {
  const id = state.conversation.thread;
  if (id === null) {
    return null;
  }
  return state.allComments.find((comment) => comment.id === id) ?? null;
}

/**
 * 並びを描き直す。一番下を見ていれば（と、`toEnd` のとき）新しいものが見えるところまで
 * ついていき、上のほうを見ていれば位置を変えずに、届いた数の印を並びの下端に出す
 * （R-AGENT-HAND）。届いたかどうかは、前に描いた並びの最後の通し番号と比べて決める。
 * 前に描いた並びが別のもの（絞り込み・ファイル・スレッドが違う）なら、比べられないので、
 * どこから描き直しても一番下から見せる。
 * @param {HTMLElement} list
 * @param {{ toEnd?: boolean }} options
 * @param {string} drawnFor 何の並びか
 * @param {number[]} seqs 描く並びの各項目の通し番号
 * @param {() => void} fill
 */
function followScroll(list, options, drawnFor, seqs, fill) {
  const newest = Math.max(0, ...seqs);
  const shownNewest = Number(list.dataset.newest ?? newest);
  const following =
    Boolean(options.toEnd) || list.dataset.drawnFor !== drawnFor || followsNewest(list);
  const top = list.scrollTop;
  fill();
  list.dataset.newest = String(newest);
  list.dataset.drawnFor = drawnFor;
  list.after(dom.cvNewer);
  if (following) {
    list.scrollTop = list.scrollHeight;
    dom.cvNewer.hidden = true;
    delete dom.cvNewer.dataset.count;
    return;
  }
  list.scrollTop = top;
  const arrived = seqs.filter((seq) => seq > shownNewest).length;
  if (arrived > 0) {
    const count = Number(dom.cvNewer.dataset.count ?? 0) + arrived;
    dom.cvNewer.dataset.count = String(count);
    dom.cvNewer.textContent = `${count} new ↓`;
    dom.cvNewer.hidden = false;
  }
}

/**
 * 一覧: 発言とスレッドを最後に書き込みがあった順に並べ、絞り込みを効かせる。
 * @param {{ toEnd?: boolean }} options
 */
function renderList(options) {
  const filter = state.conversation.filter;
  for (const choice of dom.cvFilter.querySelectorAll("button")) {
    choice.setAttribute("aria-pressed", String(choice.dataset.filter === filter));
  }
  const entry = currentEntry();
  const file = entry ? { group_id: entry.group.id, path: entry.file.path } : null;
  const items = filterConversation(
    conversationItems(state.allComments, state.messages),
    filter,
    file,
  );
  const context = { range: state.units.length > 0, commitGroups: commitGroups() };
  // 「This file」の並びは表示中のファイルで入れ替わる。ほかの絞り込みはファイルで変わらない。
  const drawnFor = JSON.stringify(filter === "file" ? [filter, file] : [filter]);
  const focusKey = focusKeyWithin(dom.cvItems);
  followScroll(dom.cvItems, options, drawnFor, items.map((item) => item.seq), () => {
    dom.cvItems.textContent = "";
    if (items.length === 0) {
      dom.cvItems.append(textEl("li", "cv-empty", "Nothing here yet"));
      return;
    }
    for (const item of items) {
      const row = el("li");
      row.append(
        item.kind === "thread" ? threadCard(item.comment, context) : messageRow(item.message),
      );
      dom.cvItems.append(row);
    }
    // 発言だけの 1 回分の行は、並びの末尾に出す（R-AGENT-HAND）。
    const row = el("li");
    if (appendHandLine(row, null)) {
      dom.cvItems.append(row);
    }
    keyPostControls(dom.cvItems);
  });
  restoreFocusKey(dom.cvItems, focusKey);
}

/**
 * 発言 1 つ。書いた人と本文。
 * @param {any} message
 * @returns {HTMLElement}
 */
function messageRow(message) {
  return post(message.author, message, "cv-msg", message.id);
}

/**
 * 書き込み 1 つ（発言・コメントの本文・返信）。書いた人で見分ける。
 * @param {string} author
 * @param {string | {body: string|null, parts?: import('../diagrams/types.js').Part[]|null}} body
 * @param {string} className
 * @param {string} id
 * @returns {HTMLElement}
 */
function post(author, body, className, id) {
  const item = el("div", `cv-post ${className}`);
  item.dataset.author = author;
  item.dataset.id = id;
  item.append(
    textEl("span", "cv-who", authorLabel(author)),
    contentView(body, (index) => keeper(id, `${id}|${index}`)),
  );
  return item;
}

/**
 * 書き込みと、スレッドの上の説明の引用の中の操作（抜粋の `Open in Code`、`Show N more lines` など）に、描き直しても変わらない鍵を付ける。
 * 書き込みの id と、操作の種類（class）と文言と、同じ種類と文言の中の何番目かで決める。並び全体の何番目かに
 * すると、`Show N more lines` を押して消えたボタンが描き直しで戻ったときに後ろの操作の鍵がずれる。
 * 図の要素は描き終わるのが後なので、ここでは鍵を付けない。
 * @param {HTMLElement} container
 */
function keyPostControls(container) {
  const items = Array.from(container.querySelectorAll(".cv-post[data-id], .cv-context"));
  for (const [index, item] of items.entries()) {
    const id = /** @type {HTMLElement} */ (item).dataset.id ?? `context${index}`;
    /** @type {Map<string, number>} */
    const seen = new Map();
    for (const control of item.querySelectorAll("button, a[href]")) {
      if (!(control instanceof HTMLElement) || control.dataset.focusKey) {
        continue;
      }
      const kind = `${control.className}|${control.getAttribute("aria-label") ?? control.textContent}`;
      const count = seen.get(kind) ?? 0;
      seen.set(kind, count + 1);
      control.dataset.focusKey = `post:${id}|${kind}|${count}`;
    }
  }
}

/**
 * スレッドの場所: グループ単位（消えたコミット）、パス、行範囲。
 * @param {any} comment
 * @param {{ unit: string | null, vanished: boolean }} info
 * @returns {HTMLElement}
 */
function place(comment, info) {
  const where = el("span", "cv-place");
  if (info.vanished) {
    where.append(textEl("span", "cv-unit vanished", "Vanished commit"));
  } else if (info.unit) {
    where.append(textEl("span", "cv-unit", unitLabel(info.unit)));
  }
  where.append(
    textEl("span", "cv-path", comment.explanation ? comment.explanation.block_id : comment.page ? comment.page.url : comment.path),
    textEl("span", "cv-where", commentLabel(comment)),
  );
  return where;
}

/** 渡した 1 回分の行の文言（画面モックの状態 3）。 */
const HAND_LINE_TEXT = {
  pending: "Waiting for the agent to pick this up",
  working: "Agent is working…",
};

/**
 * 渡した 1 回分の行を末尾に足す（R-AGENT-HAND）。行が無ければ足さない。
 * @param {HTMLElement} parent
 * @param {string | null} thread スレッドの id。null なら発言だけの 1 回分
 * @returns {boolean} 足したか
 */
function appendHandLine(parent, thread) {
  const line = handLineState(state.agent.lines, thread);
  if (line === null) {
    return false;
  }
  const row = el("span", "cv-hand-line");
  row.dataset.kemiHandLine = line;
  row.setAttribute("role", "status");
  row.textContent = HAND_LINE_TEXT[line];
  parent.append(row);
  return true;
}

/**
 * 一覧のスレッドの項目。場所、件名（コミットごと）、最後の書き込みを示し、押すとパネル全体が
 * そのスレッドになる。畳んだスレッドは場所の 1 行だけにする（R-AGENT-HAND）。
 * @param {any} comment
 * @param {{ range: boolean, commitGroups: Map<string, string> | null }} context
 * @returns {HTMLElement}
 */
function threadCard(comment, context) {
  const info = describeComment(comment, context);
  const chip = threadChip(comment, state.conversation.read, state.conversation.folded);
  const card = button(`cv-card${chip.folded ? " folded" : ""}`);
  card.dataset.id = comment.id;
  card.dataset.focusKey = `card:${comment.id}`;
  const head = el("span", "cv-card-head");
  head.append(place(comment, info));
  if (comment.outdated && !info.vanished) {
    head.append(textEl("span", "t-outdated-mark", "Outdated comment"));
  }
  if (chip.resolved) {
    head.append(textEl("span", "t-resolved-mark", "Resolved"));
  }
  if (chip.unread) {
    head.append(textEl("span", "unread-mark", "New"));
  }
  if (!chip.folded && chip.replies > 0) {
    head.append(textEl("span", "reply-count", replyCountLabel(chip.replies)));
  }
  card.append(head);
  if (!chip.folded) {
    if (info.subject) {
      card.append(textEl("span", "cv-subject", info.subject));
    }
    const replies = comment.replies || [];
    const last = replies.length > 0 ? replies[replies.length - 1] : { author: "reviewer", body: comment.body };
    const line = el("span", "cv-last");
    line.dataset.author = last.author;
    line.append(textEl("b", "cv-who", authorLabel(last.author)), textEl("span", "cv-first", firstLine(last)));
    card.append(line);
  }
  appendHandLine(card, comment.id);
  card.addEventListener("click", () => actions.openThread(comment.id));
  return card;
}

/**
 * 開いているスレッドの上の、別のスレッドに返信が届いた知らせ。押すとそのスレッドを開く（R-AGENT-HAND）。
 * @param {string} open 開いているスレッドの id
 */
function renderOtherNews(open) {
  const news = otherThreadNews(state.allComments, state.conversation.read, open);
  dom.cvOtherNew.hidden = news === null;
  if (news === null) {
    delete dom.cvOtherNew.dataset.id;
    return;
  }
  dom.cvOtherNew.dataset.id = news.id;
  dom.cvOtherNew.textContent = "";
  dom.cvOtherNew.append(
    textEl("span", "cv-other-new-text", `New reply in “${firstLine(news.body)}”`),
    textEl("span", "cv-other-new-go", "Open →"),
  );
  dom.cvOtherNew.onclick = () => actions.openThread(news.id);
}

/**
 * 開いたスレッド。見出し（一覧へ戻る、場所、操作）、対象の行の前後、本文・suggestion・返信。
 * @param {any} comment
 * @param {{ toEnd?: boolean }} options
 */
function renderThread(comment, options) {
  renderOtherNews(comment.id);
  const context = { range: state.units.length > 0, commitGroups: commitGroups() };
  const info = describeComment(comment, context);
  const chip = threadChip(comment, state.conversation.read, state.conversation.folded);
  // 見出しも本文も作り直すので、その中の操作にあったフォーカスを、描き直した同じ操作へ戻す。
  const focusKey = focusKeyWithin(dom.cvThread);
  dom.cvThreadHead.textContent = "";
  const top = el("div", "cv-thread-top");
  const back = button("cv-back");
  back.textContent = "‹ Conversation";
  back.dataset.focusKey = `thread:${comment.id}:back`;
  back.addEventListener("click", () => actions.closeThread());
  top.append(back, place(comment, info));
  dom.cvThreadHead.append(top, threadActions(comment, info, chip));

  const posts = [comment, ...(comment.replies || [])].map((item) => Number(item.seq) || 0);
  // 描き直すと編集欄は作り直されるので、書いている途中ならカーソルの位置ごと戻す。
  const editing = /** @type {HTMLTextAreaElement | null} */ (
    dom.cvThreadBody.querySelector(".cv-page-edit-text")
  );
  const caret =
    editing && document.activeElement === editing
      ? { start: editing.selectionStart, end: editing.selectionEnd }
      : null;
  followScroll(dom.cvThreadBody, options, comment.id, posts, () => {
    const opening = threadBody(comment, info);
    const editor = /** @type {HTMLTextAreaElement | null} */ (
      opening.querySelector(".cv-page-edit-text")
    );
    if (editor && caret) {
      editor.focus();
      editor.setSelectionRange(caret.start, caret.end);
    }
    keyPostControls(dom.cvThreadBody);
  });
  restoreFocusKey(dom.cvThread, focusKey);

  // 返信の欄は、開いたスレッドが変わったときだけ、そのスレッドの書きかけに入れ替える。
  if (dom.cvReply.dataset.thread !== comment.id) {
    dom.cvReply.dataset.thread = comment.id;
    dom.cvReplyText.value = state.replyDrafts.get(comment.id) ?? "";
  }
}

/**
 * 開いたスレッドの見出しの操作の並び（場所へ移る、解決、畳む、編集、削除）。
 * @param {any} comment
 * @param {ReturnType<typeof describeComment>} info
 * @param {ReturnType<typeof threadChip>} chip
 * @returns {HTMLElement}
 */
function threadActions(comment, info, chip) {
  const acts = el("div", "cv-acts");
  if (comment.page) {
    // 別の表示幅か別のページで付けたコメントには付けた幅を出し、押すとそこへ移る（R-PAGE-COMMENT）。
    const away = pageCommentElsewhere(comment, state.live);
    const go = button(away === null ? "cv-go" : "cv-go cv-page-width");
    go.textContent = away === null ? "Show on page" : `${away}px`;
    go.title = `Show ${comment.page.url} at ${comment.page.width}px`;
    // 保存している間はページも表示幅も変えられないので、移れないと出す。
    go.disabled = state.liveSaving;
    go.dataset.focusKey = `thread:${comment.id}:go`;
    go.addEventListener("click", () => actions.showPageComment(comment));
    acts.append(go);
  } else if (!info.vanished) {
    const go = button("cv-go");
    go.textContent = comment.explanation ? 'Show original explanation' : "Go to line";
    go.dataset.focusKey = `thread:${comment.id}:go`;
    go.addEventListener("click", () => actions.goToComment(comment, info.unit));
    acts.append(go);
  }
  if (!state.submitted) {
    // 解決は人間だけが付ける（R-AGENT-HAND）。
    const resolve = button("cv-resolve");
    resolve.textContent = comment.resolved ? "Reopen" : "Resolve";
    resolve.dataset.focusKey = `thread:${comment.id}:resolve`;
    resolve.addEventListener("click", () => actions.setResolved(comment, !comment.resolved));
    acts.append(resolve);
  }
  const fold = button("cv-fold");
  fold.textContent = chip.folded ? "Unfold" : "Fold";
  fold.dataset.focusKey = `thread:${comment.id}:fold`;
  fold.addEventListener("click", () => actions.setThreadFolded(comment.id, !chip.folded));
  acts.append(fold);
  if (!state.submitted && !info.vanished) {
    const edit = button("cv-edit");
    edit.textContent = "Edit";
    edit.dataset.focusKey = `thread:${comment.id}:edit`;
    edit.addEventListener("click", () =>
      comment.page || comment.explanation
        ? actions.editPageComment(comment.id)
        : actions.editFromThread(comment, info.unit),
    );
    acts.append(edit);
  }
  if (!state.submitted) {
    const remove = button("cv-delete");
    remove.textContent = "Delete";
    remove.dataset.focusKey = `thread:${comment.id}:delete`;
    remove.addEventListener("click", () => actions.confirmDeleteComment(comment));
    acts.append(remove);
  }
  return acts;
}

/**
 * 開いたスレッドの本文を描き直す。説明の引用か対象の行の前後、印、最初のコメント（suggestion と
 * outdated の知らせを添える）、返信、渡した 1 回分の行の順に並べる。
 * @param {any} comment
 * @param {ReturnType<typeof describeComment>} info
 * @returns {HTMLElement} 最初のコメント。ページや説明へのコメントを編集している間は編集欄
 */
function threadBody(comment, info) {
  dom.cvThreadBody.textContent = "";
  if (comment.explanation) {
    const quote = comment.explanation.quote;
    const context = el('div', 'cv-context');
    context.append(textEl('h3', '', quote.section_title));
    // 選んだ文字は利用者が指した箇所の手がかり。元のブロック全体もその下で読める。
    if (comment.explanation.selection) {
      const selected = textEl('blockquote', 'cv-selection', comment.explanation.selection.text);
      selected.setAttribute('aria-label', 'Selected text');
      context.append(selected);
    }
    context.append(
      partView(quote.block.part, {
        lines: comment.quote_lines ?? undefined,
        keep: keeper(comment.id, `${comment.id}|quote`),
      }),
    );
    if (quote.block.references.length) {
      context.append(
        textEl('p', '', 'Saved references. Open the original explanation to navigate using your current display version.'),
        explanationReferences(quote.block.references, false),
      );
    }
    dom.cvThreadBody.append(context);
  }
  const lines = targetLines(comment);
  if (lines.length > 0) {
    const box = el("div", "cv-context");
    for (const line of lines) {
      const row = textEl("div", `cv-line ${line.tone}${line.hit ? " hit" : ""}`, line.text);
      box.append(row);
    }
    dom.cvThreadBody.append(box);
  }
  const marks = el("div", "cv-marks");
  if (info.subject) {
    marks.append(textEl("span", "cv-subject", info.subject));
  }
  if (comment.outdated || info.vanished) {
    marks.append(textEl("span", "t-outdated-mark", "Outdated comment"));
  }
  if (comment.resolved) {
    marks.append(textEl("span", "t-resolved-mark", "Resolved"));
  }
  if (marks.childElementCount > 0) {
    dom.cvThreadBody.append(marks);
  }
  const opening =
    state.conversation.editing === comment.id && (comment.page || comment.explanation)
      ? pageCommentEditor(comment)
      : post("reviewer", comment.body, "cv-comment", comment.id);
  if (comment.suggestion) {
    const box = el("div", "t-suggestion");
    box.append(textEl("div", "sug-head", "Suggested change"));
    const pre = el("pre");
    pre.textContent =
      comment.suggestion.replacement === "" ? "(line deletion)" : comment.suggestion.replacement;
    box.append(pre);
    opening.append(
      box,
      textEl(
        "div",
        "t-note",
        "This suggestion is sent to the agent as JSON together with the comment (the agent applies it).",
      ),
    );
  }
  if (comment.outdated) {
    opening.append(
      textEl(
        "div",
        "t-outdated",
        comment.explanation ? "Outdated explanation block" : "Outdated comment — the file changed after this comment (line numbers are as of creation)",
      ),
    );
  }
  dom.cvThreadBody.append(opening);
  for (const reply of comment.replies || []) {
    dom.cvThreadBody.append(post(reply.author, reply, "cv-reply-post", reply.id));
  }
  appendHandLine(dom.cvThreadBody, comment.id);
  return opening;
}

/**
 * ページへのコメントの本文を、開いたスレッドの中で編集する欄。場所は変えない（R-PAGE-COMMENT）。
 * @param {any} comment
 * @returns {HTMLElement}
 */
function pageCommentEditor(comment) {
  const box = el("div", "cv-post cv-comment cv-page-edit");
  box.dataset.id = comment.id;
  const text = /** @type {HTMLTextAreaElement} */ (el("textarea", "cv-page-edit-text"));
  text.value = state.conversation.editDraft ?? comment.body;
  text.rows = 4;
  text.addEventListener("input", () => actions.keepPageCommentDraft(text.value));
  text.setAttribute("aria-label", "Comment");
  const row = el("div", "cv-page-edit-actions");
  const cancel = button("btn secondary cv-page-edit-cancel");
  cancel.textContent = "Cancel";
  cancel.addEventListener("click", () => actions.editPageComment(null));
  const save = button("btn primary cv-page-edit-save");
  save.textContent = "Save";
  const submit = () => {
    if (text.value.trim() !== "") {
      actions.savePageCommentBody(comment, text.value.trim());
    }
  };
  save.addEventListener("click", submit);
  text.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      submit();
    }
  });
  row.append(cancel, save);
  box.append(text, row);
  return box;
}

/**
 * 開いたスレッドの上に見せる対象の行。そのファイルの行を読んであれば（表示中のファイルか、
 * スレッドを開いたときに読んだファイル）、対象の行の前後を添える。そうでなければ（読んでいる
 * 途中、outdated、消えたコミット）、コメントが覚えている対象の行（quote）だけ。
 * @param {any} comment
 * @returns {{ text: string, tone: string, hit: boolean }[]}
 */
function targetLines(comment) {
  // ファイル全体へのコメントには対象の行が無いので、ファイルを探さない。
  if (!hasLines(comment)) {
    return [];
  }
  const entry = comment.outdated ? null : entryOfComment(comment);
  const rows = !entry
    ? []
    : isShowingFile(entry.file.id)
      ? state.rows
      : (state.cache.get(fileCacheKey(entry))?.rows ?? []);
  return threadContextLines(rows, comment, CONTEXT_LINES);
}
