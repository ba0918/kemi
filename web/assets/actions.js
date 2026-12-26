// @ts-check
// 下の層（要素を作るところ）から上の層（状態を変えてサーバを呼ぶところ）を呼ぶための
// 入れ物。中身は起動時に bindActions で 1 回だけ入れる。
//
// why not: 実装が 1 つしかない注入点は普通は作らない。それでもここに置くのは、代わりが
// 「モジュールが互いに import し合うのを認める」か「描画の関数すべてに処理の束を引数で
// 渡し回す」しか無いため。前者はどのモジュールも単独では読めなくなり、分ける意味が消える。
// 後者でも束を組む場所は結局 1 か所に要る。結線を 1 か所（app.js）に集めるほうを採った。

/**
 * グループ単位を切り替えたうえで、指定の行へ移る指定。
 * @typedef {{
 *   find: (entries: import("./state.js").Entry[]) => number,
 *   side: string,
 *   line: number | null,
 *   missing: () => void,
 * }} UnitJump
 */

/**
 * 説明の入力欄を開く要求。anchor は選んだ範囲の最後の行（図ではコメントのボタン）の今の画面上の矩形を測る。
 * 札が差し込まれたり本文が折り返し直したりするたびに測り直すので、開いた時点の矩形ではなく測り方を渡す。
 * @typedef {{blockId:string, selection:{text:string,occurrence:number}|null, anchor:()=>DOMRect|null, quote:string, returnFocus?:HTMLElement|null}} EditorRequest
 */

/**
 * @typedef {{
 *   addComment: (payload: any) => Promise<void>,
 *   selectView: (view: 'explanation'|'code'|'page') => void,
 *   syncReviewView: (view: 'code'|'page') => void,
 *   explanationChanged: () => void,
 *   explanationCodeChanged: () => void,
 *   showExplanationComment: (comment: any) => void,
 *   followExplanationReference: (reference: any, pressed?: HTMLElement) => void,
 *   openExplanationEditor: (request: EditorRequest) => void,
 *   liveView: (view: 'code'|'page', page?: string) => void,
 *   renderPartMarkdown: (body: string, host: HTMLElement) => Promise<void>,
 *   colorSavedLines: (path: string, lines: import("./content-types.js").SavedLine[], host: HTMLElement) => Promise<void>,
 *   checkSavedLines: (reference: import("./content-types.js").LineReference, saved: import("./content-types.js").SavedLine[]) => Promise<import("./content-types.js").LineStatus>,
 *   openElementCode: (part: import("./content-types.js").ContentPart, lines: import("./content-types.js").PartLines | null, id: string, origin: Element) => void,
 *   viewShown: (view: 'explanation'|'code'|'page', returning: boolean) => void,
 *   shownPartsReplaced: () => void,
 *   closeThread: () => void,
 *   loadCommitGroups: () => void,
 *   reloadThreadLines: () => void,
 *   editFromThread: (comment: any, unit: string | null) => void,
 *   openThread: (id: string) => void,
 *   setThreadFolded: (id: string, folded: boolean) => void,
 *   setResolved: (comment: any, resolved: boolean) => void,
 *   applyRenderedView: (entry: import("./state.js").Entry) => Promise<void>,
 *   beforeHand: () => Promise<void>,
 *   closeDrawer: () => void,
 *   collapseAll: () => void,
 *   closeEditor: () => void,
 *   confirmDeleteComment: (comment: any) => void,
 *   copyPath: (path: string, element: HTMLButtonElement) => void,
 *   expandAll: () => void,
 *   expandSkip: (index: number) => Promise<void>,
 *   extendSelection: (side: string, number: number) => void,
 *   editComment: (payload: any) => Promise<void>,
 *   goToComment: (comment: any, unit: string | null) => void,
 *   openEditorAt: (side: string, number: number) => void,
 *   openFileWideEditor: () => void,
 *   openBlockEditor: (index: number) => void,
 *   selectIndex: (index: number, options?: { scrollTop?: boolean }) => Promise<void>,
 *   setRendered: (entry: import("./state.js").Entry, rendered: boolean) => void,
 *   showCollapsed: (entry: import("./state.js").Entry) => void,
 *   startSelection: (side: "old" | "new", number: number) => void,
 *   toggleHighlight: (entry: import("./state.js").Entry) => void,
 *   toggleOrigin: (entry: import("./state.js").Entry) => void,
 *   toggleOriginReason: (openKey: string, sha: string) => void,
 *   toggleSeen: (file: import("./model.js").FileEntry) => void,
 *   switchUnit: (unit: string, jump: UnitJump | null) => void,
 *   tapLine: (side: "old" | "new", number: number) => void,
 *   showPageComment: (comment: any) => void,
 *   pageCommentsChanged: () => void,
 *   editPageComment: (id: string | null) => void,
 *   keepPageCommentDraft: (text: string) => void,
 *   savePageCommentBody: (comment: any, body: string) => void,
 * }} Actions
 */

/**
 * 束ねた処理。views と features はこれを呼ぶだけで、実体を import しない。
 * @type {Actions}
 */
export const actions = /** @type {Actions} */ ({});

/**
 * 起動時に 1 回だけ、処理の実体を入れる。
 * @param {Actions} bound
 */
export function bindActions(bound) {
  Object.assign(actions, bound);
}
