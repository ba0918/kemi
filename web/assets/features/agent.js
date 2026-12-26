// @ts-check
// エージェントとの往復（agent-channel.md）: スレッドの返信と解決、全体への発言、
// 「Hand to agent」、状態の表示。サーバからの通知（返信・発言・状態）は届いたらその場で
// 取り込み、見ている位置は動かさない（R-LIVE の例外）。

import { actions } from "../actions.js";
import * as api from "../api.js";
import { dom } from "../dom.js";
import { conversationShown, currentUnit, state } from "../state.js";
import { addMessage, replaceComment, threadLastSeq, withQuoteLines } from "../conversation-model.js";
import { updateComments } from "./comments.js";
import { renderConversation } from "../views/conversation.js";
import { showOverlay, showToast } from "../views/overlay.js";

/**
 * 通知で届いたエージェントの状態と未渡しの件数を取り込む。
 * @param {import("../conversation-model.js").AgentState} agent
 */
function applyAgent(agent) {
  state.agent = agent;
  renderConversation();
}

/**
 * スレッドが変わった（返信が増えた）コメントを取り込む。
 * @param {any} comment
 */
function applyThread(comment) {
  // 開いて見ているスレッドに届いた返信は、その場で読んだことにする（新着にしない）。
  if (conversationShown() && state.conversation.thread === comment.id) {
    state.conversation.read.opened.set(comment.id, threadLastSeq(comment));
  }
  updateComments((comments) => replaceComment(comments, comment));
}

/** IME で変換している欄。変換していなければ null。 */
/** @type {EventTarget | null} */
let composingIn = null;
/** 変換している間に届いた通知の取り込み。変換が終わってから行う。 */
/** @type {(() => void)[]} */
let deferred = [];

/**
 * 通知を取り込む。取り込みはコメントの欄をすべて作り直し、変換中の入力を途切れさせるので、
 * 変換している間は終わるまで待つ。変換中の欄がほかの描き直し（スクロールなど）で作り直され、
 * 変換の終わりが届かないこともあるので、その欄がもう無いかフォーカスを失っていれば待たない。
 * @param {() => void} task
 */
function whenNotComposing(task) {
  const field = composingIn;
  if (field instanceof Node && field.isConnected && document.activeElement === field) {
    deferred.push(task);
    return;
  }
  endComposition();
  task();
}

/**
 * @param {Event} event
 */
export function startComposition(event) {
  composingIn = event.target;
}

export function endComposition() {
  composingIn = null;
  const tasks = deferred;
  deferred = [];
  for (const task of tasks) {
    task();
  }
}

/**
 * 通知で届いた、スレッドが変わったコメント。
 * @param {any} comment
 */
export function receiveThread(comment) {
  whenNotComposing(() => applyThread(comment));
}

/**
 * 通知で届いたエージェントの状態。状態は渡す・返る・返信のたびに届き、そのたびに会話パネルを
 * 描き直すので、返信と同じく変換が終わるまで待つ。
 * @param {import("../conversation-model.js").AgentState} agent
 */
export function receiveAgent(agent) {
  whenNotComposing(() => applyAgent(agent));
}

/**
 * 通知で届いた発言。取り込みは開いているスレッドも描き直すので、返信と同じく変換が終わるまで待つ
 * （自分で書いた発言は書いた応答からその場で取り込む）。
 * @param {any} message
 */
export function receiveMessage(message) {
  whenNotComposing(() => applyMessage(message));
}

/** 通知が届かなかったときの読み直し。 */
export function receiveMissed() {
  whenNotComposing(() => void resyncAgent());
}

/**
 * 発言を取り込む。書いた画面には応答と通知の両方で届くが、二度は足さない。
 * @param {any} message
 */
function applyMessage(message) {
  const before = state.messages;
  state.messages = addMessage(state.messages, message);
  if (conversationShown()) {
    // 会話パネルを見ている間に届いた発言は、帯の新着の数に入れない。
    const read = state.conversation.read;
    read.messages = Math.max(read.messages, Number(message.seq) || 0);
  }
  renderConversation();
  if (state.messages !== before && message.author === "agent" && !conversationShown()) {
    showToast("New message from the agent");
  }
}

/**
 * 通知が届かなかった（取りこぼしたか、つながっていなかった）。スレッド・発言・状態を取り直す
 * （コメントの増減は更新バッジに任せる）。
 */
async function resyncAgent() {
  const comments = state.allComments;
  const messages = state.messages;
  const agent = state.agent;
  try {
    const review = await api.getReview(false, currentUnit());
    // 読んでいる間に通知か書いた応答を取り込んでいたら、読んだものはそれより古いことがある。
    // 古いもので上書きすると、届いた返信や発言が消え、状態が戻るので、読み直す。
    if (state.allComments !== comments || state.messages !== messages || state.agent !== agent) {
      await resyncAgent();
      return;
    }
    const listed = withQuoteLines(review.comments || [], review.quote_lines);
    const fresh = new Map(listed.map((/** @type {any} */ comment) => [comment.id, comment]));
    updateComments((comments) => comments.map((comment) => fresh.get(comment.id) || comment));
    state.messages = review.messages || [];
    if (review.agent) {
      state.agent = review.agent;
    }
    actions.shownPartsReplaced();
    renderConversation();
  } catch {
    // 読み直せなければ、次の通知か再読み込みで揃う。
  }
}

/** 返信を送っている間のスレッドの id。送り終えるまで、同じスレッドへは送らない。 */
const replying = new Set();

/**
 * スレッドに返信を書く。送っている間は返信の欄の送るボタンを押せなくし、もう一度送らない。書きかけと欄は、
 * 書けた後も送った本文のままのときだけ消す（送っている間に書き足した文字を残す）。
 * @param {any} comment
 * @param {string} body
 */
export async function replyTo(comment, body) {
  if (replying.has(comment.id)) {
    return;
  }
  replying.add(comment.id);
  const send = dom.cvReply.querySelector('button[type="submit"]');
  if (send instanceof HTMLButtonElement) {
    send.disabled = true;
  }
  try {
    const updated = await api.postComment({ op: "reply", id: comment.id, body });
    if (state.replyDrafts.get(comment.id) === body) {
      state.replyDrafts.delete(comment.id);
    }
    if (dom.cvReply.dataset.thread === comment.id && dom.cvReplyText.value === body) {
      dom.cvReplyText.value = "";
    }
    applyThread(updated);
  } catch (error) {
    showOverlay("could not reply", String(error));
  } finally {
    replying.delete(comment.id);
    if (send instanceof HTMLButtonElement && replying.size === 0) {
      send.disabled = false;
    }
  }
}

/**
 * 解決と、その取り消し。解決したスレッドは畳み、取り消すと開く（開き直せる。R-AGENT-HAND）。
 * @param {any} comment
 * @param {boolean} resolved
 */
export async function setResolved(comment, resolved) {
  try {
    const updated = await api.postComment({ op: "resolve", id: comment.id, resolved });
    // 畳みの上書きを捨て、解決したら畳み、解決を取り消したら開く既定に戻す。
    state.conversation.folded.delete(comment.id);
    applyThread(updated);
  } catch (error) {
    showOverlay("could not change the resolution", String(error));
  }
}

/** 発言を送っている間か。送り終えるまで、次の発言は送らない。 */
let posting = false;

/**
 * レビュー全体への発言を書く。送っている間は送るボタンを押せなくし、もう一度送らない。欄は、書けた後も送った
 * 本文のままのときだけ消す（送っている間に書き足した文字を残す）。
 * @param {string} body
 */
export async function postMessage(body) {
  if (posting) {
    return;
  }
  posting = true;
  const send = dom.cvCompose.querySelector('button[type="submit"]');
  if (send instanceof HTMLButtonElement) {
    send.disabled = true;
  }
  try {
    const message = await api.postMessage(body);
    if (dom.cvMessage.value === body) {
      dom.cvMessage.value = "";
    }
    applyMessage(message);
    renderConversation({ toEnd: true });
  } catch (error) {
    showOverlay("could not post the message", String(error));
  } finally {
    posting = false;
    if (send instanceof HTMLButtonElement) {
      send.disabled = false;
    }
  }
}

/** 前に渡した後に書いたものを、まとめてエージェントに渡す。 */
export async function handToAgent() {
  // kemi wait の前は渡せない（R-AGENT-STATE）。ボタンも押せないが、キーなどほかの入口でも同じにする。
  if (state.submitted || !state.agent.called) {
    return;
  }
  try {
    // 渡すものがあるときだけ。`--live` ではここでスナップショットを取り終えてから渡す。
    if (state.agent.unhanded > 0) {
      await actions.beforeHand();
    }
    const answer = await api.hand();
    showToast(answer.handed ? "Handed to the agent" : "Nothing new to hand to the agent");
  } catch (error) {
    showOverlay("could not hand to the agent", String(error));
  }
}
