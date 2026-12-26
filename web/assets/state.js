// @ts-check
// ページの状態と、その状態から決まる読み。ここは api も要素も触らない。

import { RecentCache, THEME_LABELS, collapseDefault, effectiveDisplay, seenProgress } from "./model.js";

/** @typedef {import("./model.js").RenderedBlock} RenderedBlock */
/** @typedef {{ url: string, size: number }} ImageSide */
import { loadCodePanelWidth, loadConversationOpen, loadConversationWidth, loadMode, loadTheme } from "./storage.js";

/** @typedef {import("./model.js").FileEntry} FileEntry */
/** @typedef {import("./model.js").LogicalRow} LogicalRow */
/** @typedef {import("./model.js").DisplayLine} DisplayLine */

export const ROW_HEIGHT = 24;

export const OVERSCAN = 12;

/** 変更間の移動で、止まる場所を画面の上端からこの分だけ下に置く（前の文脈を見せる）。 */
export const NAV_MARGIN = 48;

/**
 * 開いたファイルの行のキャッシュに残す行数の合計。数千のファイルを順に開いても、行（ハイライト済みの
 * HTML を含む）を全部持ち続けないための上限。超えたら、使ったのが古いファイルから捨てて、次に開くときに
 * 読み直す。表示中のファイルは捨てない。
 */
const FILE_CACHE_ROWS = 50000;

/**
 * 行の多さによらず行のキャッシュに残す、使ったのが新しいファイルの数。1 つで上限を超える大きなファイルでも、
 * 直前に見ていたファイルへ戻るときは読み直さない。
 */
const FILE_CACHE_RECENT = 3;

/**
 * 行のキャッシュから捨てない鍵。表示中のファイルと、会話パネルで開いているスレッドのファイル（対象の行の前後を
 * キャッシュの行から出す）。
 * @returns {string[]}
 */
function keptFileKeys() {
  const thread = state.allComments.find((comment) => comment.id === state.conversation.thread);
  const entry = thread && !thread.outdated ? entryOfComment(thread) : null;
  return entry ? [state.cacheKey, fileCacheKey(entry)] : [state.cacheKey];
}

/** 描画表示の結果のキャッシュに残すファイルの数。超えたら、使ったのが古いものから捨てる。 */
const RENDER_CACHE_FILES = 32;

/**
 * キャッシュの 1 ファイルの重さ（持っている行の数）。畳んだ形（collapsedRows）が別の並びならそれも数える。
 * @param {any} data
 * @returns {number}
 */
function cachedRows(data) {
  const rows = data.rows?.length ?? 0;
  return 1 + rows + (data.collapsedRows && data.collapsedRows !== data.rows ? data.collapsedRows.length : 0);
}

/** 会話パネルの既定の幅と、縁を掴んで変えられる幅の範囲（px）。 */
const CONVERSATION_WIDTH = 366;
export const CONVERSATION_MIN_WIDTH = 320;
export const CONVERSATION_MAX_WIDTH = 960;

/** コードの面の初期幅。変えられる範囲は会話パネルと同じ。 */
const CODE_PANEL_WIDTH = 420;

/**
 * 覚えていた右の列の幅を、縁を掴んで変えられる範囲に収める。覚えていなければ既定の幅。
 * @param {number | null} width
 * @param {number} fallback
 */
function rememberedWidth(width, fallback) {
  return width === null ? fallback : Math.min(CONVERSATION_MAX_WIDTH, Math.max(CONVERSATION_MIN_WIDTH, width));
}

/** 覚えていたテーマ。知らない値は既定の auto として読む。 */
function rememberedTheme() {
  const theme = loadTheme();
  return Object.hasOwn(THEME_LABELS, theme) ? theme : "auto";
}

/**
 * @typedef {{ file: FileEntry, group: any }} Entry
 * @typedef {{ fileId: string, side: string, start: number, end: number, anchor: number }} Selection
 * @typedef {{ fileId: string, side: string, start: number, end: number, anchor: number, wide: boolean, body: string, suggestion: string, suggestionOn: boolean, needsFocus: boolean, editId?: string, sending?: boolean }} Editor
 */

/** @type {{
 *   review: any,
 *   view: 'explanation'|'code'|'page',
 *   codeToken: string|null,
 *   explanation: {latest: any, reading: any, notification: any, screen: string, returnTo: boolean, scrollTop: number, drafts: Map<string,string>},
 *   messages: any[],
 *   agent: import("./conversation-model.js").AgentState,
 *   conversation: {
 *     panelOpen: boolean,
 *     sheetOpen: boolean,
 *     width: number,
 *     filter: import("./conversation-model.js").ConversationFilter,
 *     thread: string | null,
 *     read: import("./conversation-model.js").ReadMarks,
 *     folded: Map<string, boolean>,
 *     editing: string | null,
 *     editDraft: string | null,
 *   },
 *   codePanel: {
 *     open: boolean,
 *     tab: "code" | "conversation",
 *     part: import("./content-types.js").ContentPart | null,
 *     lines: import("./content-types.js").PartLines | null,
 *     element: string | null,
 *     width: number,
 *     conversationBefore: boolean,
 *     view: "explanation" | "code" | "page",
 *     key: string | null,
 *   },
 *   replyDrafts: Map<string, string>,
 *   readerStates: import("./conversation-model.js").ReaderStates,
 *   live: { page: string, width: number } | null,
 *   liveSaving: boolean,
 *   entries: Entry[],
 *   visible: Entry[],
 *   current: Entry|null,
 *   index: number,
 *   mode: "unified" | "split",
 *   wrap: boolean,
 *   narrow: boolean,
 *   narrowWrap: boolean,
 *   narrowComments: boolean,
 *   drawerOpen: boolean,
 *   horizontal: import("./model.js").HorizontalState,
 *   focusOnly: boolean,
 *   sortBySize: boolean,
 *   theme: string,
 *   cache: RecentCache<string, any>,
 *   rows: LogicalRow[],
 *   display: DisplayLine[],
 *   displayFileId: string | null,
 *   heights: number[],
 *   threads: { byLine: Map<number, any[]>, floating: any[] },
 *   binary: boolean,
 *   collapsedOverrides: Record<string, boolean>,
 *   highlightOverrides: Map<string, "on" | "off">,
 *   highlightCapable: boolean,
 *   highlightEnabled: boolean,
 *   dark: boolean,
 *   cacheKey: string,
 *   selectGeneration: number,
 *   selection: Selection | null,
 *   editor: Editor | null,
 *   submitted: boolean,
 *   updateAvailable: boolean,
 *   treeVersion: number,
 *   groupOpen: Map<string, boolean>,
 *   dirOpen: Map<string, boolean>,
 *   commented: Set<number>,
 *   loading: boolean,
 *   navigating: boolean,
 *   origins: Map<string, any>,
 *   originForced: Set<string>,
 *   originOpen: Map<string, string>,
 *   skipRanges: Map<number, any>,
 *   units: any[],
 *   reviews: Map<string, any>,
 *   pendingUnit: { unit: string, jump: any } | null,
 *   allComments: any[],
 *   stops: number[],
 *   rulerDirty: boolean,
 *   pendingJump: { side: string, line: number } | "first" | "last" | null,
 *   landing: { index: number, top: number, scrollTop: number, margin: number } | null,
 *   renderedFiles: Map<string, boolean>,
 *   renderInfo: { target: string | null, toggle: boolean, initial: string, reason: string | null } | null,
 *   renderCache: RecentCache<string, any>,
 *   renderedActive: boolean,
 *   renderLoading: boolean,
 *   renderFailure: string | null,
 *   rendered: {
 *     kind: "document" | "image",
 *     html: string,
 *     blocks: RenderedBlock[],
 *     oldLines: string[],
 *     newLines: string[],
 *     image: { old: ImageSide | null, new: ImageSide | null, same: boolean } | null,
 *   } | null,
 *   renderedStops: number[],
 *   renderedThreads: { byBlock: Map<number, any[]>, top: any[], floating: any[] },
 * }} */
export const state = {
  review: null,
  view: 'code',
  codeToken: null,
  explanation: {latest:null,reading:null,notification:null,screen:Array.from(crypto.getRandomValues(new Uint8Array(16)),byte=>byte.toString(16).padStart(2,'0')).join(''),returnTo:false,scrollTop:0,drafts:new Map()},
  // エージェントとの往復（agent-channel.md）。発言、状態と未渡しの件数（サーバが数える）、
  // 書きかけの返信（描き直しで消さないため。ページの間だけ）。
  messages: [],
  agent: { called: false, status: "not-connected", unhanded: 0, lines: [] },
  // 会話パネル（R-VIEW）。広い画面の開閉と幅は表示の好みとして覚え（R-SERVE）、狭い画面の
  // シートは覚えずに閉じた状態で始める（R-NARROW）。どちらの開閉も、もう片方を書き換えない。
  // 開いているスレッド、絞り込み、どこまで読んだか、畳んだスレッドは
  // ページを開いている間だけ持つ。
  conversation: {
    panelOpen: loadConversationOpen(),
    sheetOpen: false,
    width: rememberedWidth(loadConversationWidth(), CONVERSATION_WIDTH),
    filter: "all",
    thread: null,
    read: { loaded: 0, opened: new Map(), messages: 0 },
    folded: new Map(),
    // スレッドの中で本文を編集しているページへのコメント（live.md の R-PAGE-COMMENT）。
    editing: null,
    // その本文の書きかけ。会話が描き直されても消えないようにここに置く。書き始める前は null。
    editDraft: null,
  },
  // 図の要素から開くコードの面（R-EXPLANATION-CODE-PANEL）。会話パネルと右の列を交代で使う。
  // conversationBefore は開く前に会話パネル（狭い画面ではシート）を開いていたか。閉じたらそこへ戻す。
  // view は面を開いた見方（面はその見方のもの）。key は図のパーツの場所（element-references.js の shownParts）。
  codePanel: {
    open: false,
    tab: "code",
    part: null,
    lines: null,
    element: null,
    width: rememberedWidth(loadCodePanelWidth(), CODE_PANEL_WIDTH),
    conversationBefore: false,
    view: "explanation",
    key: null,
  },
  replyDrafts: new Map(),
  // 会話パネルを描き直しても残す読み手の状態。ページを開いている間だけ持ち、消えた書き込みの分は描くたびに捨てる。
  readerStates: new Map(),
  // `--live` のページの見方で見ているページと表示幅。ページの見方でなければ null。
  live: null,
  // `--live` のページへのコメントを保存している間。ページも表示幅も変えられない（live.md の R-PAGE-COMMENT）。
  liveSaving: false,
  entries: [],
  visible: [],
  current: null,
  index: 0,
  mode: loadMode(),
  wrap: false,
  // 狭い画面（R-NARROW）。幅は app.js の matchMedia が入れる。折返しの値はページを
  // 開いている間だけ覚え、localStorage には入れない。
  narrow: false,
  narrowWrap: true,
  // 狭い画面の札。「Comments」の切り替え（ページを開いている間だけ覚える）で札を隠す。
  narrowComments: true,
  drawerOpen: false,
  horizontal: { entry: null, width: 0, left: 0 },
  focusOnly: false,
  sortBySize: false,
  theme: rememberedTheme(),
  cache: new RecentCache(FILE_CACHE_ROWS, cachedRows, () => keptFileKeys(), FILE_CACHE_RECENT),
  // 表示中のファイルの行。入れるときは、その鍵（cacheKey）のキャッシュの rows と同じ配列にする（写しを入れない）。
  // 同じ配列かで、キャッシュの行のまま表示しているか（features/display.js の showingCached）と、畳んだ形のままか
  // （collapseAll、allLinesExpanded）を見分ける。
  rows: [],
  display: [],
  displayFileId: null,
  heights: [],
  threads: { byLine: new Map(), floating: [] },
  binary: false,
  collapsedOverrides: {},
  highlightOverrides: new Map(),
  highlightCapable: false,
  highlightEnabled: false,
  dark: false,
  cacheKey: "",
  selectGeneration: 0,
  selection: null,
  editor: null,
  submitted: false,
  updateAvailable: false,
  treeVersion: 0,
  groupOpen: new Map(),
  dirOpen: new Map(),
  commented: new Set(),
  loading: false,
  navigating: false,
  origins: new Map(),
  originForced: new Set(),
  originOpen: new Map(),
  skipRanges: new Map(),
  units: [],
  reviews: new Map(),
  pendingUnit: null,
  allComments: [],
  stops: [],
  rulerDirty: true,
  pendingJump: null,
  landing: null,
  // 描画表示（R-RENDER）。ファイルごとの切り替えはページを開いている間だけ覚え、
  // localStorage にもサーバのセッション状態にも書かない。
  renderedFiles: new Map(),
  renderInfo: null,
  renderCache: new RecentCache(RENDER_CACHE_FILES, () => 1, () => [state.cacheKey]),
  renderedActive: false,
  renderLoading: false,
  renderFailure: null,
  rendered: null,
  renderedStops: [],
  renderedThreads: { byBlock: new Map(), top: [], floating: [] },
};

/** 会話パネル（狭い画面ではシート）の中身を見せているか。 */
export function conversationShown() {
  if (codePanelShown()) {
    return false;
  }
  return state.narrow ? state.conversation.sheetOpen : state.conversation.panelOpen;
}

/** 右の列（狭い画面では下からのシート）にコードの面を出しているか。 */
export function codePanelShown() {
  return state.codePanel.open && state.codePanel.tab === "code";
}

export function explanationInteractable() {
  return state.view === 'explanation' && !(state.narrow && conversationShown());
}

export function currentEntry() {
  return state.current;
}

/** 表示中のグループ単位（"file" か "commit"）。単位を持たないレビューと、読み込む前は null。 */
export function currentUnit() {
  return state.review?.unit ?? null;
}

/** 描画に使う表示モード。狭い画面では常に 1 列（R-NARROW）。 */
export function displayMode() {
  return effectiveDisplay(state).mode;
}

/** 描画に使う折返し。狭い画面では狭い画面用の値（R-NARROW）。 */
export function displayWrap() {
  return effectiveDisplay(state).wrap;
}

/**
 * 札を描くコメントだけに絞る。狭い画面で「Comments」で隠している間は描かない（R-NARROW）。
 * 編集中のコメントは、入力欄が消えないよう常に描く。
 * @param {any[]} comments
 * @returns {any[]}
 */
export function shownComments(comments) {
  if (!state.narrow || state.narrowComments) {
    return comments;
  }
  const editing = state.editor ? state.editor.editId : undefined;
  return comments.filter((comment) => comment.id === editing);
}

/**
 * 表示中のファイルが指定のファイルと一致するか。
 *
 * 応答待ちの間に別ファイルへ切り替えて戻っても表示を更新できるよう、
 * 一致は選択の世代ではなくファイル id で判定する。
 * @param {string} fileId
 * @returns {boolean}
 */
export function isShowingFile(fileId) {
  const entry = currentEntry();
  return entry !== null && entry.file.id === fileId;
}

/**
 * @param {any} review
 * @returns {Entry[]}
 */
export function flatten(review) {
  /** @type {Entry[]} */
  const entries = [];
  for (const group of review.groups) {
    for (const file of group.files) {
      entries.push({ file, group });
    }
  }
  return entries;
}

/**
 * （グループ, パス）ごとのコメント。state.allComments を差し替えたときだけ作り直す（どこも並びを
 * その場で書き換えない）。ファイルごとに全コメントを走査すると、ツリーの作り直しが
 * O(ファイル × コメント) になる。
 * @type {{ comments: any[], byFile: Map<string, any[]> } | null}
 */
let commentIndex = null;

/**
 * @param {string} groupId
 * @param {string} path
 */
function fileKey(groupId, path) {
  return `${groupId}\0${path}`;
}

/**
 * ファイルのコメント（ファイル全体のコメントを含む）。コメントの JSON は submit の契約の
 * 形でファイル id を持たないので、サーバが id を振るのと同じ（グループ, パス）で対応付ける。
 * 返す並びは索引のものなので、書き換えない。
 * @param {Entry} entry
 * @returns {any[]}
 */
export function commentsOf(entry) {
  if (commentIndex === null || commentIndex.comments !== state.allComments) {
    /** @type {Map<string, any[]>} */
    const byFile = new Map();
    for (const comment of state.allComments) {
      if (typeof comment.group_id !== "string" || typeof comment.path !== "string") {
        continue;
      }
      const key = fileKey(comment.group_id, comment.path);
      const list = byFile.get(key);
      if (list) {
        list.push(comment);
      } else {
        byFile.set(key, [comment]);
      }
    }
    commentIndex = { comments: state.allComments, byFile };
  }
  return commentIndex.byFile.get(fileKey(entry.group.id, entry.file.path)) ?? [];
}

/** 表示中のファイルのコメント。ファイルを選んでいなければ空。 */
export function currentComments() {
  const entry = currentEntry();
  return entry ? commentsOf(entry) : [];
}

/**
 * コメントの付いたファイル。表示中の単位のほか、読んである単位からも探す（グループ id は
 * 単位をまたいで重ならない）。見つからなければ null（消えたコミットや、まだ読んでいない単位）。
 * @param {any} comment
 * @returns {Entry | null}
 */
export function entryOfComment(comment) {
  /** @param {Entry[]} entries */
  const find = (entries) =>
    entries.find(
      (entry) => entry.group.id === comment.group_id && entry.file.path === comment.path,
    ) ?? null;
  const here = find(state.entries);
  if (here) {
    return here;
  }
  for (const review of state.reviews.values()) {
    const found = find(flatten(review));
    if (found) {
      return found;
    }
  }
  return null;
}

/**
 * 表示中のファイルを描画表示で見たいか。切り替えていなければ `api/file` の既定に従う。
 * @param {Entry} entry
 * @returns {boolean}
 */
export function renderedWanted(entry) {
  const chosen = state.renderedFiles.get(entry.file.id);
  if (chosen !== undefined) {
    return chosen;
  }
  return Boolean(state.renderInfo && state.renderInfo.initial === "rendered");
}

/**
 * 描画表示の切り替えが押せるか。対象でない、取得中、事前に分かる描画不可では押せない。
 * @returns {boolean}
 */
export function renderToggleEnabled() {
  const info = state.renderInfo;
  return Boolean(info && info.toggle && !info.reason) && !state.loading && !state.renderLoading;
}

/**
 * ファイルの行データのキャッシュの鍵。着色は表示色とハイライトの指定で変わる。
 * @param {Entry} entry
 * @returns {string}
 */
export function fileCacheKey(entry) {
  const id = entry.file.id;
  const override = state.highlightOverrides.get(id);
  return `${id}|${state.dark ? 1 : 0}|${override ?? "auto"}`;
}

/**
 * 行データと描画表示を取るときの表示色とハイライトの指定。キャッシュの鍵（fileCacheKey）と同じ値から作る。
 * @param {string} fileId
 * @returns {{ dark: boolean, highlight: "on" | "off" | undefined }}
 */
export function colorOptions(fileId) {
  return { dark: state.dark, highlight: state.highlightOverrides.get(fileId) };
}

/**
 * @param {string} fileId
 * @returns {string}
 */
export function originKey(fileId) {
  return `${fileId}|${state.originForced.has(fileId) ? 1 : 0}`;
}

/** 最終形（由来を持つ単位）を表示しているか。 */
export function originAvailable() {
  return currentUnit() === "file";
}

/** 表示中のファイルで由来の行を出すか。上限を超えるファイルは有効にしたときだけ。 */
export function originShown() {
  const entry = currentEntry();
  if (!entry || !originAvailable() || state.binary) {
    return false;
  }
  return state.highlightCapable || state.originForced.has(entry.file.id);
}

/** 表示中のファイルの由来。取得中は "pending"、まだなら undefined。 */
export function currentOrigin() {
  const entry = currentEntry();
  return entry ? state.origins.get(originKey(entry.file.id)) : undefined;
}

/** 表示中のファイルで止まれる場所。畳まれたノイズやバイナリでは止まらない。 */
export function reachableStops() {
  const entry = currentEntry();
  if (!entry || state.binary || collapseDefault(entry.file, state.collapsedOverrides)) {
    return [];
  }
  return state.stops;
}

/**
 * グループ id ごとのファイル。state.entries を作り直したときだけ数え直す。見出しごとに全ファイルを
 * 走査すると、ツリーの作り直しが O(グループ × ファイル) になる。見たの印はファイルの中で書き換わる
 * ので、ファイルの並びを覚えておけば数は最新になる。
 * @type {{ entries: Entry[], files: Map<string, FileEntry[]> } | null}
 */
let groupFiles = null;

/**
 * @param {string} groupId
 * @returns {{ seen: number, total: number, done: boolean }}
 */
export function groupProgressFor(groupId) {
  if (groupFiles === null || groupFiles.entries !== state.entries) {
    /** @type {Map<string, FileEntry[]>} */
    const files = new Map();
    for (const entry of state.entries) {
      const list = files.get(entry.group.id);
      if (list) {
        list.push(entry.file);
      } else {
        files.set(entry.group.id, [entry.file]);
      }
    }
    groupFiles = { entries: state.entries, files };
  }
  return seenProgress(groupFiles.files.get(groupId) ?? []);
}

export function allLinesExpanded() {
  const data = state.cache.get(state.cacheKey);
  if (!data || !data.collapsedRows) {
    return false;
  }
  return (
    state.rows !== data.collapsedRows &&
    !state.rows.some((row) => row.kind === "skip")
  );
}

/**
 * @param {"old" | "new"} side
 * @param {number} number
 * @returns {boolean}
 */
export function selectionContains(side, number) {
  const selection = state.selection;
  return Boolean(
    selection &&
      selection.side === side &&
      number >= selection.start &&
      number <= selection.end,
  );
}

/**
 * 選択中の範囲の最後の行か。狭い画面では、この行にだけ `+` を出す（R-NARROW）。
 * @param {"old" | "new"} side
 * @param {number} number
 * @returns {boolean}
 */
export function selectionEndsAt(side, number) {
  const selection = state.selection;
  return Boolean(selection && selection.side === side && selection.end === number);
}

export function selectionText() {
  const selection = state.selection;
  if (!selection) {
    return "";
  }
  const texts = [];
  for (const row of state.rows) {
    const line = selection.side === "new" ? row.new : row.old;
    if (
      line &&
      Number(line.number) >= selection.start &&
      Number(line.number) <= selection.end
    ) {
      texts.push(line.text);
    }
  }
  return texts.join("\n");
}

/** コミットごとの単位の、グループ id と件名（読んであれば）。 */
export function commitGroups() {
  const review = state.reviews.get("commit");
  if (!review) {
    return null;
  }
  return new Map(review.groups.map((/** @type {any} */ group) => [group.id, group.title]));
}
