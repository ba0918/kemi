// @ts-check
// `--live` のページの見方（live.md の R-PAGE-VIEW）の純粋な読み。要素も通信も触らない。
// `--live` のレビューでだけ読み込む（R-VERIFY: ほかのレビューはページ用のファイルを読まない）。

/** 表示幅の既定の候補（R-PAGE-VIEW）。 */
export const WIDTH_CHOICES = [390, 768, 1280];
export const WIDTH_MIN = 320;
export const WIDTH_MAX = 3840;

/**
 * 入れた表示幅を読む。範囲の外と整数でないものは、範囲を添えて断る。
 * @param {string} text
 * @returns {{ ok: true, width: number } | { ok: false, message: string }}
 */
export function parseWidth(text) {
  const trimmed = text.trim();
  const width = /^\d+$/.test(trimmed) ? Number(trimmed) : NaN;
  if (Number.isInteger(width) && width >= WIDTH_MIN && width <= WIDTH_MAX) {
    return { ok: true, width };
  }
  return { ok: false, message: `Enter a width from ${WIDTH_MIN} to ${WIDTH_MAX}` };
}

/**
 * 表示幅のページを枠の幅に収める倍率。縮めるだけで、広げない。
 * @param {number} paneWidth
 * @param {number} width
 * @returns {number}
 */
export function fitScale(paneWidth, width) {
  if (paneWidth <= 0 || width <= 0) {
    return 1;
  }
  return Math.min(1, paneWidth / width);
}

/**
 * ページを区別する鍵。パスとクエリで、`#` から後ろは見ない（R-PAGE-VIEW）。
 * @param {string} path
 * @returns {string}
 */
export function pageKey(path) {
  const withoutFragment = path.split("#")[0];
  return withoutFragment === "" ? "/" : withoutFragment;
}

/**
 * 中継のオリジン。レビュー画面と同じホスト名で開く（中継用の cookie はホストで決まり、
 * ポートを区別しないので、同じホスト名なら付く）。
 * @param {string} protocol
 * @param {string} hostname
 * @param {number} port
 * @returns {string}
 */
export function liveOrigin(protocol, hostname, port) {
  return `${protocol}//${hostname}:${port}`;
}

/**
 * @typedef {{ page: string, width: number }} PageWidth
 * @typedef {{ page: string, widths: number[], current: boolean, mock: boolean, comments: number }} PageTreeItem
 */

/**
 * ページのツリー（R-PAGE-VIEW）。表示中のページと、スナップショット・コメント・モックの割り当てのいずれかが
 * あるページを、パスの順に並べる。各ページには、スナップショットを取った表示幅とコメントを付けた表示幅を
 * 小さい順に、コメントの数とともに。
 * @param {{ current: string, snapshots: PageWidth[], mocks: Set<string>, comments: PageWidth[] }} input
 * @returns {PageTreeItem[]}
 */
export function buildPageTree({ current, snapshots, mocks, comments }) {
  /** @type {Map<string, { widths: Set<number>, comments: number }>} */
  const pages = new Map();
  const add = (/** @type {string} */ page) => {
    let item = pages.get(page);
    if (!item) {
      item = { widths: new Set(), comments: 0 };
      pages.set(page, item);
    }
    return item;
  };
  add(current);
  for (const snapshot of snapshots) {
    add(snapshot.page).widths.add(snapshot.width);
  }
  for (const comment of comments) {
    const item = add(comment.page);
    item.widths.add(comment.width);
    item.comments += 1;
  }
  for (const page of mocks) {
    add(page);
  }
  return [...pages.entries()]
    .sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0))
    .map(([page, item]) => ({
      page,
      widths: [...item.widths].sort((left, right) => left - right),
      current: page === current,
      mock: mocks.has(page),
      comments: item.comments,
    }));
}

/**
 * スナップショットの見出し（中身は持たない）。
 * `unsaved` は、セッションがあるのに保存できなかったもの（live.md の R-PAGE-SESSION）。
 * @typedef {{ id: string, kind: string, page: string, width: number, unsaved?: boolean }} SnapshotSummary
 */

/**
 * 比べる相手のスナップショット（live-compare.md の R-PAGE-REF）。時点を選んでいればその
 * スナップショットで、ページか表示幅が違えば無い。選んでいなければ、そのページと表示幅の
 * ものから、最後に渡した時点 → 開始時 → 最後に手で取ったもの、の順に最初に見つかったもの。
 * @param {SnapshotSummary[]} snapshots 取った順
 * @param {string} page
 * @param {number} width
 * @param {string | null} chosen 選んだ時点（スナップショットの id）
 * @returns {SnapshotSummary | null}
 */
export function chooseSnapshot(snapshots, page, width, chosen) {
  const here = snapshots.filter((snapshot) => snapshot.page === page && snapshot.width === width);
  if (chosen !== null) {
    return here.find((snapshot) => snapshot.id === chosen) ?? null;
  }
  for (const kind of ["handed", "start", "manual"]) {
    const found = here.filter((snapshot) => snapshot.kind === kind).at(-1);
    if (found) {
      return found;
    }
  }
  return null;
}

/**
 * 開始時のスナップショットを今取るか（live.md の R-PAGE-SNAPSHOT）。預けた一覧がまだ分からない間は
 * 取らない: 復元したレビューでは一覧に開始時のものがあり、先に取ると既定の比べる相手が今の見た目に
 * 替わる（R-PAGE-SESSION の反例）。
 * @param {{ taken: boolean, reachable: boolean, snapshots: SnapshotSummary[] | null }} at
 *   taken は取りに行ったか、snapshots は預けた一覧（読む前は null）
 * @returns {boolean}
 */
export function startSnapshotDue({ taken, reachable, snapshots }) {
  return !taken && reachable && snapshots !== null && !snapshots.some((snapshot) => snapshot.kind === "start");
}

/** @type {Record<string, string>} */
const KIND_LABELS = { start: "Start", handed: "Handed", manual: "Recorded" };

/**
 * 時点の呼び名。開始時はひとつ、渡した時点と手で取った時点は種類ごとに数える。
 * @param {SnapshotSummary[]} snapshots 取った順
 * @param {SnapshotSummary} snapshot
 * @returns {string}
 */
export function snapshotLabel(snapshots, snapshot) {
  const label = KIND_LABELS[snapshot.kind] ?? snapshot.kind;
  if (snapshot.kind === "start") {
    return label;
  }
  const index = snapshots.filter((other) => other.kind === snapshot.kind).indexOf(snapshot);
  return `${label} ${index + 1}`;
}

/** 選択肢の中の時点の並び（live-compare.md の R-PAGE-REF）。 */
const OPTION_KINDS = ["handed", "start", "manual"];

/**
 * 比べる相手の選択に並べる時点。そのページのスナップショットを、渡した時点 → 開始時 → 手で取った時点の順に、
 * 同じ種類の中は新しい順に、表示幅を添えて。
 * @param {SnapshotSummary[]} snapshots 取った順
 * @param {string} page
 * @returns {{ id: string, label: string }[]}
 */
export function snapshotOptions(snapshots, page) {
  const here = snapshots.filter((snapshot) => snapshot.page === page);
  return OPTION_KINDS.flatMap((kind) => here.filter((snapshot) => snapshot.kind === kind).reverse()).map((snapshot) => ({
    id: snapshot.id,
    label: optionLabel(snapshots, snapshot),
  }));
}

/**
 * @param {SnapshotSummary[]} snapshots 取った順
 * @param {SnapshotSummary} snapshot
 * @returns {string}
 */
function optionLabel(snapshots, snapshot) {
  const label = `${snapshotLabel(snapshots, snapshot)} · ${snapshot.width}`;
  return snapshot.unsaved ? `${label} · not saved` : label;
}

/** 自動の選び方の短い説明。選択肢のそばに出す（R-PAGE-REF）。 */
export const AUTO_RULE = "Auto picks, in order: the last snapshot you handed → Start → the last one you recorded.";

/** 比べる相手の選択肢の最後の「モックのファイル」の値。選ぶと選択は変えずにモックのパネルを開く（R-PAGE-MOCK）。 */
export const MOCK_FILE_CHOICE = "mock-file";

/**
 * 比べる相手の選択肢（R-PAGE-REF）。自動 → 渡した時点 → 開始時 → 手で取った時点 → 割り当てたモック → モックのファイル。
 * 自動の名前には、いまのページと表示幅で自動が選んでいる時点を、その時点の選択肢と同じ名前で入れる。
 * @param {{ snapshots: SnapshotSummary[], page: string, width: number, mock: string | null }} input
 * @returns {{ value: string, label: string }[]}
 */
export function referenceOptions({ snapshots, page, width, mock }) {
  const picked = chooseSnapshot(snapshots, page, width, null);
  const auto = picked ? `Auto — ${optionLabel(snapshots, picked)}` : "Auto — not recorded at this width";
  return [
    { value: "latest", label: auto },
    ...snapshotOptions(snapshots, page).map((option) => ({ value: option.id, label: option.label })),
    ...(mock === null ? [] : [{ value: "mock", label: mockLabel(mock) }]),
    { value: MOCK_FILE_CHOICE, label: "Mock file…" },
  ];
}

/**
 * いま比べている相手の名前。選択肢の項目と同じ作り（R-PAGE-REF）。
 * @param {SnapshotSummary[]} snapshots 取った順
 * @param {Reference} reference
 * @returns {string}
 */
export function referenceName(snapshots, reference) {
  switch (reference.type) {
    case "snapshot":
      return optionLabel(snapshots, reference.snapshot);
    case "mock":
      return mockLabel(reference.path);
    case "none":
      return "Not recorded";
  }
}

/**
 * @param {string} path
 * @returns {string}
 */
function mockLabel(path) {
  return `Mock: ${path}`;
}

/**
 * 見比べ方の見出し（R-PAGE-REF）。重ねて透かす間は、両方の名前と透かし具合。透かし具合が端のときは見えている方を
 * 出し、重ねていることも分かる書き方にする（見る対象だけの見出しと同じにしない）。狭い画面では見比べ方によらず
 * 1 枚ずつ見る（R-PAGE-VIEW）ので、見ている 1 枚に合わせる: 動いているページなら見る対象だけの見出し、比べる相手
 * ならその名前。
 * @param {{ compare: "now" | "side" | "overlay", reference: string, opacity: number, shown?: "live" | "ref" | null }} input
 *   reference は比べる相手の名前、opacity は重ねた比べる相手の不透明度（0〜100）、shown は狭い画面で見ている 1 枚
 *   （広い画面では null）
 * @returns {string}
 */
export function compareHeading({ compare, reference, opacity, shown = null }) {
  if (shown === "ref") {
    return reference;
  }
  if (compare === "now" || shown === "live") {
    return "Now";
  }
  if (compare === "side") {
    return "Side by side";
  }
  if (opacity <= 0) {
    return "Overlay — Now only visible";
  }
  if (opacity >= 100) {
    return `Overlay — ${reference} only visible`;
  }
  return `Overlay — Now ⇄ ${reference} · ${opacity}%`;
}

/**
 * 保存できなかったスナップショットの知らせ。レビューの間は使えるが、復元すると消える
 * （live.md の R-PAGE-SESSION）。保存したものでは空。
 * @param {SnapshotSummary} snapshot
 * @returns {string}
 */
export function unsavedSnapshotNotice(snapshot) {
  return snapshot.unsaved ? "Not saved: this snapshot is gone when the review is resumed" : "";
}

/**
 * ページへのコメントを足した応答から、画像を保存できなかった知らせを作る（20 MB の規則。
 * live.md の R-PAGE-SESSION）。保存したとき・画像が無いときは空。
 * @param {{ image_unsaved?: boolean }} answer
 * @returns {string}
 */
export function imageUnsavedNotice(answer) {
  return answer.image_unsaved === true
    ? "The comment was saved without its image: the session's files would exceed 20 MB"
    : "";
}

/**
 * @typedef {{ type: "mock", path: string } | { type: "snapshot", snapshot: SnapshotSummary } | { type: "none" }} Reference
 */

/**
 * 比べる相手（live-compare.md の R-PAGE-REF）。選んでいなければ、モックを割り当てたページは
 * モック、無ければスナップショットの既定の順。`latest` はモックがあってもスナップショットの
 * 既定の順で、スナップショットの id はその時点。モックを選んでいても割り当てが無ければ
 * スナップショットに戻る。
 * @param {{ snapshots: SnapshotSummary[], mock: string | null, page: string, width: number, chosen: string | undefined }} input
 * @returns {Reference}
 */
export function chooseReference({ snapshots, mock, page, width, chosen }) {
  if (mock !== null && (chosen === undefined || chosen === "mock")) {
    return { type: "mock", path: mock };
  }
  const point = chosen === undefined || chosen === "mock" || chosen === "latest" ? null : chosen;
  const snapshot = chooseSnapshot(snapshots, page, width, point);
  return snapshot ? { type: "snapshot", snapshot } : { type: "none" };
}

/**
 * スナップショットを写し終えたときのページ（パスとクエリ）と表示幅が、写し始めたときと同じか（live.md の R-PAGE-SNAPSHOT）。
 * 写す間は読み込みを待つので、その間に SPA の中で移ったり幅が変わったりすると、写しは前後の DOM が混ざる。
 * web/live/page.js に同じ関数の写しがある（page.js はモジュールを import できない。一致は web/live/page.test.js が確認する）。
 * @param {{ page: string, width: number }} start
 * @param {{ page: string, width: number }} end
 */
export function samePageView(start, end) {
  return start.page === end.page && start.width === end.width;
}

/**
 * スタイルシートを写しの <style> に埋め込むときの扱い（live.md の R-PAGE-SNAPSHOT）。元のシートが効く media を
 * 写しの media の属性に移し（無ければ付けない）、無効のシート（disabled や、選ばれていない代わりのシート）は
 * ページに効いていないので写さない（null）。web/live/page.js に同じ関数の写しがある（一致は web/live/page.test.js が確認する）。
 * @param {{ media: string, disabled: boolean }} sheet media は元のシートの media の文字列（無ければ空）
 * @returns {{ media: string | null } | null}
 */
export function inlinedSheet(sheet) {
  return sheet.disabled ? null : { media: sheet.media || null };
}

/**
 * 比べる相手がスナップショットのとき、その枠と空いた所に何を出すか（live.md の R-PAGE-SNAPSHOT）。枠を出すのは、選んで
 * いるスナップショットの中身が枠に入っているときだけ。読み込んでいる間は前のものを新しいものとして見せず、取り寄せ
 * られなかったときは枠の代わりにそのことを出す。
 * @param {{ selected: string, framed: string, unloadable: boolean }} input
 *   selected は選んでいるスナップショット、framed は今枠に入っているもの（無ければ空）、unloadable は selected を取り寄せられなかったか
 * @returns {{ frame: boolean, text: string }} text は空いた所に出す文（出さなければ空）
 */
export function snapshotPane({ selected, framed, unloadable }) {
  if (framed === selected) {
    return { frame: true, text: "" };
  }
  return { frame: false, text: unloadable ? "The snapshot could not be loaded." : "" };
}

/**
 * モックを出し始めるか（live-compare.md の R-PAGE-MOCK）。条件（ページ・表示幅・見比べ方・URL）が変わったとき、
 * 読み直す操作を押したとき、比べる相手の側が隠れていた状態から見える状態になったとき（狭い画面で比べる相手の
 * 1 枚に切り替えたとき）に読む。隠れるときは読まない。
 * @param {{ key: string, visible: boolean }} shown 前に出したときの条件と、そのとき比べる相手の側が見えていたか
 * @param {{ key: string, visible: boolean }} next これから出す条件と、比べる相手の側が見えるか
 * @param {boolean} reloadAsked 読み直す操作を押した
 */
export function mockStarts(shown, next, reloadAsked) {
  return reloadAsked || next.key !== shown.key || (next.visible && !shown.visible);
}

/**
 * 帯の知らせに添える操作。`undo-mock` は外したモックを同じパスで割り当て直し、`show-recorded` は手で取ったものを見る。
 * @typedef {"undo-mock" | "show-recorded"} BandAction
 * @typedef {{ text: string, kind: "waiting" | "done", label: string, title: string, action: BandAction | null }} BandNotice
 */

/**
 * 帯の知らせ。出すのは 1 つで、取れなかった理由 → モックの取り消しを断った理由 → 外したモック（取り消す操作つき。
 * live-compare.md の R-PAGE-MOCK）→ 手で取って比べる相手を切り替えたこと（R-PAGE-REF）→ 保存しなかった
 * スナップショット（live.md の R-PAGE-SESSION）の順に、最初にあるもの。取り消しを断った理由・外したモック・手で取った
 * ものは、表示中のページのものだけ。手で取ったものは、それが今も比べる相手のときだけ知らせ、それを見ていない間
 * （広い画面では見る対象だけ、狭い画面では動いているページの側）だけ、それを見る操作を添える。
 * @param {{
 *   refNotice: string,
 *   undoMockFailed: { page: string, text: string } | null,
 *   removedMock: { page: string, path: string } | null,
 *   recorded: { page: string, id: string } | null,
 *   chosen: string | undefined,
 *   reference: Reference,
 *   snapshots: SnapshotSummary[],
 *   page: string,
 *   narrow: boolean,
 *   side: "live" | "ref",
 *   compare: "now" | "side" | "overlay",
 * }} input
 *   refNotice は取れなかったときの知らせ（無ければ空）、chosen は表示中のページで選んだ時点、reference はその比べる相手、
 *   snapshots は取った順
 * @returns {BandNotice}
 */
export function bandNotice({ refNotice, undoMockFailed, removedMock, recorded, chosen, reference, snapshots, page, narrow, side, compare }) {
  const text = refNotice === "" && undoMockFailed !== null && undoMockFailed.page === page ? undoMockFailed.text : refNotice;
  if (text !== "") {
    return { text, kind: "waiting", label: "", title: "", action: null };
  }
  if (removedMock !== null && removedMock.page === page) {
    return {
      text: `Mock removed · ${removedMock.path}`,
      kind: "done",
      label: "Undo",
      title: `Assign ${removedMock.path} again`,
      action: "undo-mock",
    };
  }
  if (
    recorded !== null &&
    recorded.page === page &&
    chosen === recorded.id &&
    reference.type === "snapshot" &&
    reference.snapshot.id === recorded.id
  ) {
    // 取ったものを見る: 広い画面では並べる見比べ方に、狭い画面では比べる相手の 1 枚に切り替える。
    const unseen = narrow ? side === "live" : compare === "now";
    const title = narrow ? "Show the recorded snapshot" : "Show the recorded snapshot side by side";
    return {
      text: `Comparing from ${snapshotLabel(snapshots, reference.snapshot)}`,
      kind: "done",
      label: unseen ? "Compare →" : "",
      title: unseen ? title : "",
      action: unseen ? "show-recorded" : null,
    };
  }
  const unsaved = reference.type === "snapshot" ? unsavedSnapshotNotice(reference.snapshot) : "";
  return { text: unsaved, kind: "waiting", label: "", title: "", action: null };
}

/**
 * 重ねて透かすときの比べる相手の置き方（live-compare.md の DC2）。比べる相手は自分では
 * スクロールしない（スクリプトを止めた枠、別のオリジンの枠）ので、中身の高さで描き、
 * 見る対象のスクロールの分だけ外側でずらす。
 * @param {{ scale: number, viewportHeight: number, scrollX: number, scrollY: number, contentHeight: number }} input
 * @returns {{ height: number, transform: string }}
 */
export function overlayPlacement({ scale, viewportHeight, scrollX, scrollY, contentHeight }) {
  const height = Math.max(viewportHeight / scale, contentHeight);
  const x = -scrollX * scale;
  const y = -scrollY * scale;
  return { height, transform: `translate(${x === 0 ? 0 : x}px, ${y === 0 ? 0 : y}px) scale(${scale})` };
}

/**
 * 消えた要素の行を押したときに、比べる相手の側のその要素を見せる位置（R-PAGE-DIFF）。要素を枠の縦の真ん中に置く
 * 位置（枠より高い要素は上端を枠の上端に）を求める。重ねて透かすときはページをその位置までスクロールさせ、ページが
 * 短くてそこまでスクロールできなければ末尾より下へずらす（そろえたまま。live-compare.md の DC2）。並べるときと狭い
 * 画面では、比べる相手を中身の高さで描いて外側でずらし、ずらすのは中身の末尾が枠の下端に来るまで。値はどれも
 * 文書の座標（ページの CSS ピクセル）。
 * @param {{ top: number, height: number, viewHeight: number, pageHeight: number, snapshotHeight: number, overlaid: boolean }} input
 *   top と height は要素の上端と高さ、viewHeight は枠の高さ、pageHeight は動いているページの中身の高さ、
 *   snapshotHeight はスナップショットの文書の高さ
 * @returns {{ y: number, overscroll: boolean }} 重ねて透かすときは、ページをスクロールさせる位置と、末尾より下へずらすか。
 *   そうでなければ、比べる相手をずらす量（overscroll は false）
 */
export function revealRemoved({ top, height, viewHeight, pageHeight, snapshotHeight, overlaid }) {
  const centered = Math.max(0, top - Math.max(0, viewHeight - height) / 2);
  if (overlaid) {
    return { y: centered, overscroll: centered > Math.max(0, pageHeight - viewHeight) };
  }
  const contentHeight = Math.max(viewHeight, snapshotHeight);
  return { y: Math.min(centered, contentHeight - viewHeight), overscroll: false };
}

/**
 * 比べる相手をずらした形の置き方（消えた要素の行を押した後。R-PAGE-DIFF）。比べる相手の枠は中を動かせないので、
 * 中身の高さ（枠より短ければ枠の高さ）で描き、外側で `y`（文書の座標）だけ上へずらす。`y` は、中身の上端から、
 * 末尾が枠の下端に来るまでに収める。`origin` は比べる相手の文書の左上が枠の外側のどこにあるか（画面のピクセル）。
 * @param {{ y: number, viewHeight: number, snapshotHeight: number, scale: number }} input
 * @returns {{ y: number, height: number, transform: string, origin: { x: number, y: number } }}
 */
export function shiftedPlacement({ y, viewHeight, snapshotHeight, scale }) {
  const height = Math.max(viewHeight, snapshotHeight);
  const shift = Math.max(0, Math.min(y, height - viewHeight));
  return {
    y: shift,
    height,
    transform: `translate(0px, ${-shift * scale}px) scale(${scale})`,
    origin: { x: 0, y: -shift * scale },
  };
}

/** 比べる相手の側の光を、要素の箱から離す幅（画面のピクセル）。 */
const GLOW_GAP = 4;

/**
 * 比べる相手の側で消えた要素を光らせる箱（画面のピクセル）。要素の箱（スナップショットの文書の座標の
 * [左, 上, 幅, 高さ]）を倍率で縮めて、比べる相手の文書の左上の位置（origin）だけずらし、少し離して囲む。
 * @param {{ origin: { x: number, y: number }, box: number[], scale: number }} input
 * @returns {{ left: number, top: number, width: number, height: number }}
 */
export function glowBox({ origin, box, scale }) {
  const [left, top, width, height] = box;
  return {
    left: origin.x + left * scale - GLOW_GAP,
    top: origin.y + top * scale - GLOW_GAP,
    width: width * scale + GLOW_GAP * 2,
    height: height * scale + GLOW_GAP * 2,
  };
}

/**
 * 重ねて透かす間に末尾より下へずらしているとき、上へのホイールでまずずらした分を戻す（live-compare.md の DC2）。
 * 戻しきれなかった残りをページに送る。ずらした分を戻しきったら、ずらすのをやめる。
 * @param {{ deltaY: number, beyond: number, y: number }} input
 *   deltaY はホイールの縦の量（負なら上。文書の座標）、beyond はページのスクロールで届かない分、y はずらして
 *   見せている位置
 * @returns {{ deltaY: number, y: number | null } | null} 戻さないときは null。y が null なら、ずらすのをやめる
 */
export function consumeOverscroll({ deltaY, beyond, y }) {
  if (deltaY < 0 && beyond > 0) {
    const back = Math.min(-deltaY, beyond);
    return { deltaY: deltaY + back, y: back < beyond ? y - back : null };
  }
  return null;
}

/**
 * 等倍で枠より広いページの中の箱を見せるための、枠の横のスクロールの位置（R-PAGE-DIFF の行を押したとき）。
 * 箱が枠の中にあれば今のまま、はみ出していれば箱を枠の真ん中に、枠より広い箱はその左端を枠の左端に置く。
 * 値はどれも枠の中の画面のピクセル。
 * @param {{ left: number, width: number, scrollLeft: number, viewportWidth: number }} input
 * @returns {number}
 */
export function revealScrollLeft({ left, width, scrollLeft, viewportWidth }) {
  if (left >= scrollLeft && left + width <= scrollLeft + viewportWidth) {
    return scrollLeft;
  }
  if (width >= viewportWidth) {
    return Math.max(0, left);
  }
  return Math.max(0, left - (viewportWidth - width) / 2);
}

/**
 * 書いている途中のページへのコメント（live.md の R-PAGE-COMMENT）。場所は最初の場所の URL と表示幅のものなので、
 * それも覚える。場所の番号は置いた順に 1 からの連番で、場所を消すと詰め直し、本文の `#n` も同じ対応で書き換える。
 * `dangling` は、消した場所を指していた `#n` の本文の中の範囲。詰め直した後の番号と同じ字面になりうるので、
 * 字面ではなく範囲で覚え、本文の編集に合わせて動かす。
 * @typedef {{ selector: string, text: string, rect: { x: number, y: number, w: number, h: number } }} PlaceElement
 * 矢印とペンは、意味のある要素（`html` と `body` を除く）が無ければ `elements` が空の「範囲だけ」の場所。
 * @typedef {{ kind: "element" | "arrow" | "pen", points: { x: number, y: number }[], elements: PlaceElement[] }} NewPlace
 * @typedef {NewPlace & { n: number }} Place
 * @typedef {{ start: number, end: number }} Span
 * @typedef {{ url: string, width: number, places: Place[], body: string, dangling: Span[] }} PlaceDraft
 * 本文の中の、どの場所も指さない `#n`。`removed` は消した場所を指していたもの、そうでなければ場所の数を超える番号。
 * @typedef {Span & { n: number, removed: boolean }} StrayRef
 */

/**
 * @param {string} url
 * @param {number} width
 * @returns {PlaceDraft}
 */
export function emptyDraft(url, width) {
  return { url, width, places: [], body: "", dangling: [] };
}

/**
 * 書きかけのコメントの場所が、見ている URL と表示幅のものでないとき、その URL と表示幅（R-PAGE-COMMENT）。
 * 場所が 1 つも無ければ、どこにも結びついていない。
 * @param {PlaceDraft} draft
 * @param {string} url
 * @param {number} width
 * @returns {{ url: string, width: number } | null}
 */
export function draftElsewhere(draft, url, width) {
  if (draft.places.length === 0 || (draft.url === url && draft.width === width)) {
    return null;
  }
  return { url: draft.url, width: draft.width };
}

/**
 * 書きかけのコメントを保存できるか（R-PAGE-COMMENT）: 場所が 1 つ以上あり、本文が空でなく、どの場所も指さない `#n` が
 * 本文に無く、書きかけの URL と表示幅を見ている（画像は場所のあるページで作るので、保存はそこに戻ってから）。
 * @param {PlaceDraft} draft
 * @param {string} url 見ている URL
 * @param {number} width 見ている表示幅
 * @returns {boolean}
 */
export function draftSavable(draft, url, width) {
  return draft.places.length > 0 && draft.body.trim() !== "" && strayRefs(draft).length === 0 && draftElsewhere(draft, url, width) === null;
}

/**
 * ページに描かせる場所の組。`look` は描き方で、保存したコメントの `saved`（番号の無い小さな印）と `focus`（番号付き）、
 * 書いているコメントの `draft`。
 * @typedef {{ places: unknown[], look: "saved" | "focus" | "draft", comment?: string }} PlaceSet
 */

/**
 * ページの上に描かせる場所の組（R-PAGE-COMMENT）。保存したコメントの場所は、そのコメントの URL と表示幅で見ている
 * ときだけで、開いているスレッドのものは番号付き、ほかは番号の無い小さな印。書いているコメントの場所も、その URL と
 * 表示幅で見ているときだけ、最後に置く。
 * @param {{
 *   comments: { id: string, page: { url: string, width: number, places: unknown[] } }[],
 *   draft: PlaceDraft,
 *   page: string,
 *   width: number,
 *   thread: string | null,
 * }} input
 *   comments はページへのコメント、page と width は見ている URL と表示幅、thread は開いているスレッドのコメント
 * @returns {PlaceSet[]}
 */
export function placeSets({ comments, draft, page, width, thread }) {
  const here = (/** @type {string} */ url, /** @type {number} */ at) => url === page && at === width;
  /** @type {PlaceSet[]} */
  const sets = comments
    .filter((comment) => here(comment.page.url, comment.page.width))
    .map((comment) => ({
      places: comment.page.places,
      look: thread === comment.id ? "focus" : "saved",
      comment: comment.id,
    }));
  if (here(draft.url, draft.width) && draft.places.length > 0) {
    sets.push({ places: draft.places, look: "draft" });
  }
  return sets;
}

/** 保存したコメントの短い名前の長さの上限（文字数）。 */
const SHORT_NAME_LIMIT = 40;

/**
 * 保存したコメントの短い名前。ページの上の印に触れたとき、どのコメントかを示す（R-PAGE-COMMENT）。本文の最初の
 * 空でない行を、上限で切る。
 * @param {string} body
 * @returns {string}
 */
export function commentShortName(body) {
  const line = body.split("\n").map((text) => text.trim()).find((text) => text !== "") ?? "";
  const chars = [...line];
  return chars.length > SHORT_NAME_LIMIT ? `${chars.slice(0, SHORT_NAME_LIMIT).join("")}…` : line;
}

/**
 * 場所の一覧の行に出す、場所が指すもの。要素の無い場所は範囲だけ（R-PAGE-COMMENT）。
 * @param {Place} place
 * @returns {string}
 */
export function placeSummary(place) {
  const first = place.elements[0];
  if (!first) {
    return "Area only (no element)";
  }
  if (place.kind === "pen") {
    return `${place.elements.length} element${place.elements.length === 1 ? "" : "s"} inside`;
  }
  return `${place.kind === "arrow" ? "→ " : ""}${first.selector}${first.text ? ` “${first.text.slice(0, 40)}”` : ""}`;
}

/**
 * 矢印とペンの、保存する点（R-PAGE-COMMENT の「矢印とペンの点」）。描いている間の点（文書の座標）を最も近い整数に
 * 丸め、続けて並んだ同じ点を 1 つにまとめ、許容 1 CSS ピクセルで間引く。間引いた後の点が 2 つ未満か、最後の 2 点が
 * 同じ点になる線は場所にせず、null を返す（矢印は先の三角の向きが決まらず、ペンは 1 つの点に重なって線が出ない）。
 * 手順も場所にしない条件も、矢印とペンで同じ。
 * @param {{ x: number, y: number }[]} points 描いている間の点（文書の座標）
 * @returns {{ x: number, y: number }[] | null}
 */
export function strokePoints(points) {
  /** @type {{ x: number, y: number }[]} */
  const rounded = [];
  for (const point of points) {
    // 点はページの答えで別のオリジンから届くので、点そのものが null などの壊れた形でも止まらずに 0 と読む。
    const next = { x: roundCoordinate(point?.x), y: roundCoordinate(point?.y) };
    const last = rounded.at(-1);
    if (!last || last.x !== next.x || last.y !== next.y) {
      rounded.push(next);
    }
  }
  const kept = thinPoints(rounded);
  const [from, to] = kept.slice(-2);
  if (!from || !to || (from.x === to.x && from.y === to.y)) {
    return null;
  }
  return kept;
}

/**
 * 最も近い整数。ちょうど .5 は大きい方へ（Math.round と同じ）。-0 は 0 にする（JSON では同じだが、比べると別の値に
 * なる）。ページの答えは別のオリジンから届くので、数でない値は 0 にする（page.js の finite と同じ）。
 * @param {number} value
 * @returns {number}
 */
function roundCoordinate(value) {
  const rounded = Number.isFinite(value) ? Math.round(value) : 0;
  return rounded === 0 ? 0 : rounded;
}

/**
 * Ramer–Douglas–Peucker で、許容 1 を超えてずれる点だけを残す。両端は残し、順は変えない。
 * 座標は整数で、比べる値は BigInt で計算する（倍精度の数では、線の広がりが大きいと比べる値が 2^53 を超えて丸まり、
 * どの点を残すかが変わりうる）。
 * @param {{ x: number, y: number }[]} points 整数の座標
 * @returns {{ x: number, y: number }[]}
 */
function thinPoints(points) {
  if (points.length < 3) {
    return points;
  }
  const exact = points.map(({ x, y }) => ({ x: BigInt(x), y: BigInt(y) }));
  const keep = points.map((_, index) => index === 0 || index === points.length - 1);
  // 再帰せずに分けた区間を積む（点の多い線で呼び出しが深くならないように）。
  /** @type {[number, number][]} */
  const ranges = [[0, points.length - 1]];
  for (let range = ranges.pop(); range; range = ranges.pop()) {
    const [first, last] = range;
    const farthest = farthestBeyondOne(exact, first, last);
    if (farthest !== null) {
      keep[farthest] = true;
      ranges.push([first, farthest], [farthest, last]);
    }
  }
  return points.filter((_, index) => keep[index]);
}

/**
 * 区間の両端の間の点のうち、両端を結ぶ線分（両端が同じ点ならその点）から最も遠く、1 を超えて離れた点の位置。
 * 無ければ null。最も遠い点が 2 つ以上あれば前の点。距離の 2 乗に L（両端の距離の 2 乗）を掛けた整数で比べる。
 * @param {{ x: bigint, y: bigint }[]} points
 * @param {number} first
 * @param {number} last
 * @returns {number | null}
 */
function farthestBeyondOne(points, first, last) {
  const a = points[first];
  const b = points[last];
  const ab = { x: b.x - a.x, y: b.y - a.y };
  const length = ab.x * ab.x + ab.y * ab.y;
  let farthest = null;
  let most = -1n;
  for (let index = first + 1; index < last; index += 1) {
    const scaled = scaledDistance(points[index], a, b, length);
    if (scaled > most) {
      most = scaled;
      farthest = index;
    }
  }
  // 両端が同じ点なら L を掛けていないので、1 と比べる。
  return most > (length === 0n ? 1n : length) ? farthest : null;
}

/**
 * 点 p から線分 ab までの距離の 2 乗に L = |ab|² を掛けた整数。a と b が同じ点なら、L を掛けずに |ap|²。
 * @param {{ x: bigint, y: bigint }} p
 * @param {{ x: bigint, y: bigint }} a
 * @param {{ x: bigint, y: bigint }} b
 * @param {bigint} length L
 * @returns {bigint}
 */
function scaledDistance(p, a, b, length) {
  const ap = { x: p.x - a.x, y: p.y - a.y };
  if (length === 0n) {
    return ap.x * ap.x + ap.y * ap.y;
  }
  const ab = { x: b.x - a.x, y: b.y - a.y };
  const t = ap.x * ab.x + ap.y * ab.y;
  if (t < 0n) {
    return (ap.x * ap.x + ap.y * ap.y) * length;
  }
  if (t > length) {
    const bp = { x: p.x - b.x, y: p.y - b.y };
    return (bp.x * bp.x + bp.y * bp.y) * length;
  }
  const cross = ab.x * ap.y - ab.y * ap.x;
  return cross * cross;
}

/**
 * 場所を足す。同じ要素をもう一度選んだら、その要素の場所を外す。場所は最初の場所の URL と表示幅のものだけなので、
 * 別の URL か表示幅では足さない。場所が 1 つも無ければ、足す場所の URL と表示幅に移る。
 * @param {PlaceDraft} draft
 * @param {NewPlace} place
 * @param {string} url
 * @param {number} width
 * @returns {PlaceDraft}
 */
export function addPlace(draft, place, url, width) {
  if (draftElsewhere(draft, url, width)) {
    return draft;
  }
  const base = { ...draft, url, width };
  const selector = place.kind === "element" ? place.elements[0]?.selector : undefined;
  const chosen = base.places.find((item) => item.kind === "element" && selector !== undefined && item.elements[0]?.selector === selector);
  if (chosen) {
    return removePlace(base, chosen.n);
  }
  return { ...base, places: [...base.places, { ...place, n: base.places.length + 1 }] };
}

/**
 * 場所を消し、残りを置いた順に 1 から振り直す。本文の `#n` は同じ対応で書き換え、消した場所を指していたものは
 * 字面のまま残して宙に浮いた範囲として覚える。前から宙に浮いている範囲は書き換えない。
 * @param {PlaceDraft} draft
 * @param {number} n
 * @returns {PlaceDraft}
 */
export function removePlace(draft, n) {
  const kept = draft.places.filter((item) => item.n !== n);
  if (kept.length === draft.places.length) {
    return draft;
  }
  /** @type {Map<number, number>} */
  const renumbered = new Map(kept.map((item, index) => [item.n, index + 1]));
  let body = "";
  let from = 0;
  /** @type {Span[]} */
  const dangling = [];
  let shift = 0;
  let old = 0;
  const shiftedUpTo = (/** @type {number} */ position) => {
    while (old < draft.dangling.length && draft.dangling[old].start < position) {
      const span = draft.dangling[old];
      dangling.push({ start: span.start + shift, end: span.end + shift });
      old += 1;
    }
  };
  for (const ref of references(draft.body)) {
    if (draft.dangling.some((span) => span.start === ref.start)) {
      continue;
    }
    shiftedUpTo(ref.start);
    body += draft.body.slice(from, ref.start);
    from = ref.end;
    const start = ref.start + shift;
    const next = renumbered.get(ref.n);
    const text = ref.n === n || next === undefined ? draft.body.slice(ref.start, ref.end) : `#${next}`;
    if (ref.n === n) {
      dangling.push({ start, end: start + text.length });
    }
    body += text;
    shift += text.length - (ref.end - ref.start);
  }
  shiftedUpTo(Infinity);
  body += draft.body.slice(from);
  return {
    ...draft,
    places: kept.map((item, index) => ({ ...item, n: index + 1 })),
    body,
    dangling: dangling.sort((left, right) => left.start - right.start),
  };
}

/**
 * 最後に足した場所を外す。
 * @param {PlaceDraft} draft
 * @returns {PlaceDraft}
 */
export function undoPlace(draft) {
  const last = draft.places.at(-1);
  return last ? removePlace(draft, last.n) : draft;
}

/**
 * 書く欄の 1 回の入力で書き換わった、前の本文の区間。入力の前の選択と、入力の後のカーソルの位置から求める
 * （打つ・貼るは選択を置き換えてその後ろにカーソルが来て、Backspace はカーソルの前を、Delete は後ろを消す）。
 * 前後の字面の比べ合わせでは、同じ字面が続く所で区間を決められないため。
 * @param {Span} selection 入力の前の選択
 * @param {number} caret 入力の後のカーソルの位置
 * @param {number} delta 本文の長さの増減
 * @returns {Span}
 */
export function editedSpan(selection, caret, delta) {
  return { start: Math.min(selection.start, caret), end: caret - delta };
}

/**
 * 本文を書き換える。`edit` は書き換わった前の本文の区間（書く欄の選択から求めたもの）。宙に浮いた範囲は、
 * 区間より前ならそのまま、後ろなら増減だけずらし、区間にかかったもの（範囲の中を編集・削除した、後ろに数字を
 * 続けて別の番号にした）は外す。`edit` が前後の本文と合わないとき（取り消しの操作など、書く欄が区間を
 * 正しく示さない入力）は、前後の一致する部分の外を書き換わった区間とみなす。
 * @param {PlaceDraft} draft
 * @param {string} body
 * @param {Span} edit
 * @returns {PlaceDraft}
 */
export function editBody(draft, body, edit) {
  const before = draft.body;
  const delta = body.length - before.length;
  const { start, end } = fitsEdit(before, body, edit) ? edit : guessedEdit(before, body);
  /** @type {Span[]} */
  const dangling = [];
  for (const span of draft.dangling) {
    const moved = span.end <= start ? span : span.start >= end ? { start: span.start + delta, end: span.end + delta } : null;
    if (moved && body.slice(moved.start, moved.end) === before.slice(span.start, span.end) && !/\d/.test(body[moved.end] ?? "")) {
      dangling.push(moved);
    }
  }
  return { ...draft, body, dangling };
}

/**
 * 前の本文の `edit` の区間だけを書き換えると後の本文になるか。
 * @param {string} before
 * @param {string} after
 * @param {Span} edit
 */
function fitsEdit(before, after, edit) {
  const inserted = edit.end - edit.start + after.length - before.length;
  return (
    edit.start >= 0 &&
    edit.end <= before.length &&
    inserted >= 0 &&
    after.slice(0, edit.start) === before.slice(0, edit.start) &&
    after.slice(edit.start + inserted) === before.slice(edit.end)
  );
}

/**
 * 前後の一致する部分の外を、書き換わった区間とみなす。
 * @param {string} before
 * @param {string} after
 * @returns {Span}
 */
function guessedEdit(before, after) {
  const limit = Math.min(before.length, after.length);
  let prefix = 0;
  while (prefix < limit && before[prefix] === after[prefix]) {
    prefix += 1;
  }
  let suffix = 0;
  while (suffix < limit - prefix && before[before.length - 1 - suffix] === after[after.length - 1 - suffix]) {
    suffix += 1;
  }
  return { start: prefix, end: before.length - suffix };
}

/**
 * 本文の中の、どの場所も指さない `#n`（消した場所を指していたものと、場所の数を超える番号）。本文の順に。
 * @param {PlaceDraft} draft
 * @returns {StrayRef[]}
 */
export function strayRefs(draft) {
  return references(draft.body).flatMap((ref) => {
    const removed = draft.dangling.some((span) => span.start === ref.start);
    return removed || ref.n < 1 || ref.n > draft.places.length ? [{ ...ref, removed }] : [];
  });
}

/**
 * 本文の `#n`: `#` に続く数字の続く限り。`#` の付かない数字は参照ではない（R-PAGE-COMMENT）。
 * @param {string} body
 * @returns {(Span & { n: number })[]}
 */
function references(body) {
  return [...body.matchAll(/#(\d+)/g)].map((match) => ({
    start: match.index,
    end: match.index + match[0].length,
    n: Number(match[1]),
  }));
}
