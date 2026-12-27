import assert from "node:assert/strict";
import { test } from "node:test";

import {
  RecentCache,
  pageCommentElsewhere,
  buildTree,
  collapseDefault,
  commentLabel,
  countLabel,
  replyCountLabel,
  draftKey,
  filterAndSortFiles,
  formatBytes,
  isDarkTheme,
  keyAction,
  lineAnchor,
  lineOffsets,
  metaItems,
  clampSidePaneWidth,
  sidePaneDefaultWidth,
  sidePaneKeyWidth,
  rightColumnKeyWidth,
  nextHighlightOverride,
  nextTheme,
  placeThreads,
  plusSides,
  resolveTheme,
  suggestionAllowed,
  toDisplayLines,
  windowFor,
  withRowIndex,
  navStops,
  navCurrentIndex,
  navNextTarget,
  navPrevTarget,
  nextFileIndex,
  hasStops,
  commitTypeBox,
  statusLetter,
  rangeAfterSkip,
  skipHidingLine,
  sideTone,
  toneSign,
  rulerTone,
  blockTone,
  unitSwitchOrder,
  unitSwitchTarget,
  originJumpTarget,
  seenProgress,
  updateBadgeView,
  rulerMarks,
  commentedLines,
  threadContextLines,
  submitSummary,
  commentCountChanges,
  treeOrder,
  hasLoadedStops,
  collapseLoadedRows,
  carryHeights,
  anchorIndex,
  rowAtOffset,
  displayRowKey,
  placeRenderedComments,
  headerComments,
  clearedFileView,
  commentableBlock,
  sentEditor,
  closesAfterSave,
  renderedLineJump,
  renderedStops,
  tapSelection,
  shownLineNumbers,
  effectiveDisplay,
  unhandedNotice,
  editingSuggestionText,
  mergeBaseNote,
  KEY_HELP,
  treeKeyMove,
} from "./model.js";
import { describeComment } from "./conversation-model.js";

test("説明コメントはファイル全体や消えたコミットとして扱わない", () => {
  const comment={target_type:"explanation",explanation:{revision:1,block_id:"intent"},group_id:null,start_line:null};
  assert.match(commentLabel(comment),/Explanation/);
  assert.equal(describeComment(comment,{range:true,commitGroups:new Map()}).vanished,false);
});

/** @typedef {import("./model.js").LogicalRow} LogicalRow */
/** @typedef {import("./model.js").FileEntry} FileEntry */

/**
 * @param {number} number
 * @param {string} text
 * @returns {import("./model.js").LogicalRow}
 */
function equal(number, text) {
  return {
    kind: "equal",
    old: { number, text },
    new: { number, text },
    old_segments: [],
    new_segments: [],
  };
}

/**
 * @param {string} oldText
 * @param {string} newText
 * @returns {import("./model.js").LogicalRow}
 */
function replace(oldText, newText) {
  return {
    kind: "replace",
    old: { number: 5, text: oldText },
    new: { number: 5, text: newText },
    old_segments: [{ text: oldText, changed: true }],
    new_segments: [{ text: newText, changed: true }],
  };
}

/**
 * @param {number} number
 * @param {string} oldText
 * @param {string} newText
 * @returns {import("./model.js").LogicalRow}
 */
function replaceAt(number, oldText, newText) {
  return {
    kind: "replace",
    old: { number, text: oldText },
    new: { number, text: newText },
    old_segments: [{ text: oldText, changed: true }],
    new_segments: [{ text: newText, changed: true }],
  };
}

/**
 * @param {number} number
 * @param {string} text
 * @returns {import("./model.js").LogicalRow}
 */
function deleted(number, text) {
  return {
    kind: "delete",
    old: { number, text },
    new: null,
    old_segments: [],
    new_segments: [],
  };
}

/**
 * @param {number} number
 * @param {string} text
 * @returns {import("./model.js").LogicalRow}
 */
function inserted(number, text) {
  return {
    kind: "insert",
    old: null,
    new: { number, text },
    old_segments: [],
    new_segments: [],
  };
}

/**
 * @param {number} count
 * @returns {import("./model.js").LogicalRow}
 */
function skip(count) {
  return {
    kind: "skip",
    count,
    from: 3,
    to: 3 + count,
    old_start: 4,
    new_start: 4,
  };
}

/**
 * @param {string} path
 * @param {number} add
 * @param {number} del
 * @param {Partial<FileEntry>} [extra]
 * @returns {FileEntry}
 */
function file(path, add, del, extra = {}) {
  return {
    id: `f-${path}`,
    path,
    old_path: null,
    status: "modify",
    add,
    del,
    binary: false,
    old_size: 0,
    new_size: 0,
    focus: false,
    note: "",
    noise: false,
    seen: false,
    collapsed: false,
    ...extra,
  };
}

test("unified_shows_removed_block_before_added_block", () => {
  const rows = [
    equal(1, "a"),
    replaceAt(2, "old2", "new2"),
    replaceAt(3, "old3", "new3"),
    replaceAt(4, "old4", "new4"),
    equal(5, "e"),
  ];

  const lines = toDisplayLines(rows, "unified");

  assert.deepEqual(
    lines.map((line) => line.kind),
    ["equal", "replace-old", "replace-old", "replace-old", "replace-new", "replace-new", "replace-new", "equal"],
  );
  assert.deepEqual(
    lines.slice(1, 7).map((line) => (line.oldLine ?? line.newLine)?.text),
    ["old2", "old3", "old4", "new2", "new3", "new4"],
  );
});

test("unified_keeps_leftover_deletes_with_the_removed_block_and_inserts_with_the_added_block", () => {
  const rows = [replaceAt(2, "old2", "new2"), deleted(3, "gone"), equal(4, "d"), replaceAt(5, "o", "n"), inserted(6, "added"), skip(7)];

  const lines = toDisplayLines(rows, "unified");

  assert.deepEqual(
    lines.map((line) => line.kind),
    ["replace-old", "delete", "replace-new", "equal", "replace-old", "replace-new", "insert", "skip"],
  );
});

test("unified_keeps_word_highlights_with_each_side_of_the_pair", () => {
  const lines = toDisplayLines([replaceAt(2, "old2", "new2"), replaceAt(3, "old3", "new3")], "unified");

  assert.deepEqual(lines[1].oldSegments, [{ text: "old3", changed: true }]);
  assert.deepEqual(lines[1].newSegments, []);
  assert.deepEqual(lines[3].newSegments, [{ text: "new3", changed: true }]);
  assert.deepEqual(lines[3].oldSegments, []);
});

test("unified_reordering_keeps_logical_index_for_expanding_skips", () => {
  const rows = [skip(3), replaceAt(4, "o4", "n4"), replaceAt(5, "o5", "n5"), skip(2)];

  const lines = toDisplayLines(rows, "unified");

  assert.deepEqual(
    lines.map((line) => line.logicalIndex),
    [0, 1, 2, 1, 2, 3],
  );
  assert.equal(lines[5].skip, rows[3]);
});

test("位置の付いていない行は、withRowIndex と同じく折りたたみの from と to で位置を数える", () => {
  const rows = [
    { kind: "skip", count: 3, from: 0, to: 3 },
    replaceAt(4, "o4", "n4"),
    equal(5, "e"),
    { kind: "skip", count: 10, from: 5, to: 15 },
    inserted(16, "x"),
  ];

  for (const mode of /** @type {const} */ (["unified", "split"])) {
    const raw = toDisplayLines(rows, mode, { origin: true });
    const indexed = toDisplayLines(withRowIndex(rows), mode, { origin: true });
    assert.deepEqual(
      raw.map((line) => [line.kind, line.row, line.block]),
      indexed.map((line) => [line.kind, line.row, line.block]),
    );
  }
});

test("unified_shows_a_500k_line_file_rewritten_wholesale", () => {
  const count = 500_000;
  const rows = Array.from({ length: count }, (_, index) => replaceAt(index + 1, `o${index}`, `n${index}`));

  const lines = toDisplayLines(rows, "unified");

  assert.equal(lines.length, count * 2);
  assert.equal(lines[count - 1].oldLine?.text, `o${count - 1}`);
  assert.equal(lines[count].newLine?.text, "n0");
});

test("toDisplayLines_split_keeps_one_line_per_logical_row", () => {
  const rows = [equal(1, "a"), replace("old", "new"), deleted(6, "gone"), skip(7)];
  const lines = toDisplayLines(rows, "split");

  assert.deepEqual(
    lines.map((line) => line.kind),
    ["equal", "replace", "delete", "skip"],
  );
  assert.equal(lines[1].oldLine?.text, "old");
  assert.equal(lines[1].newLine?.text, "new");
  assert.equal(lines[2].newLine, null);
});

test("lineOffsets_and_windowFor_use_fixed_heights", () => {
  const heights = new Array(100).fill(20);
  const offsets = lineOffsets(heights);
  assert.equal(offsets.length, 101);
  assert.equal(offsets[10], 200);
  assert.equal(offsets[100], 2000);

  const window = windowFor(offsets, 250, 100, 2);
  assert.deepEqual(window, { start: 10, end: 20 });
});

test("windowFor_clamps_at_both_ends", () => {
  const offsets = lineOffsets(new Array(10).fill(20));

  assert.deepEqual(windowFor(offsets, -50, 100, 2), { start: 0, end: 7 });
  assert.deepEqual(windowFor(offsets, 190, 100, 2), { start: 7, end: 10 });
});

test("windowFor_supports_varying_heights", () => {
  const heights = [100, 20, 20, 20, 100, 20];
  const offsets = lineOffsets(heights);

  const window = windowFor(offsets, 110, 60, 0);
  assert.deepEqual(window, { start: 1, end: 5 });
});

test("keyAction_moves_between_files_and_toggles_view", () => {
  assert.deepEqual(keyAction("j", 3, 0), { type: "file", index: 1 });
  assert.deepEqual(keyAction("k", 3, 0), { type: "file", index: 0 });
  assert.deepEqual(keyAction("s", 3, 0), { type: "mode", mode: "split" });
  assert.deepEqual(keyAction("u", 3, 0), { type: "mode", mode: "unified" });
  assert.deepEqual(keyAction("w", 3, 0), { type: "wrap", value: true });
  assert.deepEqual(keyAction("x", 3, 0), { type: "none" });
});

test("filterAndSortFiles_keeps_input_order_by_default", () => {
  const files = [file("b.rs", 5, 5), file("a.rs", 1, 1), file("c.rs", 3, 3)];
  const result = filterAndSortFiles(files, { focusOnly: false, sortBySize: false });

  assert.deepEqual(
    result.map((entry) => entry.path),
    ["b.rs", "a.rs", "c.rs"],
  );
});

test("filterAndSortFiles_sorts_by_change_size_when_asked", () => {
  const files = [file("b.rs", 5, 5), file("a.rs", 1, 1), file("c.rs", 30, 30)];
  const result = filterAndSortFiles(files, { focusOnly: false, sortBySize: true });

  assert.deepEqual(
    result.map((entry) => entry.path),
    ["c.rs", "b.rs", "a.rs"],
  );
});

test("filterAndSortFiles_keeps_only_focus_when_asked", () => {
  const files = [
    file("a.rs", 1, 1),
    file("b.rs", 2, 2, { focus: true }),
    file("c.rs", 3, 3, { focus: true }),
  ];
  const result = filterAndSortFiles(files, { focusOnly: true, sortBySize: false });

  assert.deepEqual(
    result.map((entry) => entry.path),
    ["b.rs", "c.rs"],
  );
});

test("collapseDefault_uses_server_state_and_local_override", () => {
  // サーバが返す collapsed は「ノイズの既定」か「前回開いた状態」の結果。
  const noisy = file("Cargo.lock", 1, 1, { noise: true, collapsed: true });
  assert.equal(collapseDefault(noisy, {}), true);
  assert.equal(collapseDefault(noisy, { [noisy.id]: false }), false);
  const opened = file("Cargo.lock", 1, 1, { noise: true, collapsed: false });
  assert.equal(collapseDefault(opened, {}), false);
  assert.equal(collapseDefault(file("a.rs", 1, 1), {}), false);
});

test("formatBytes_uses_binary_units", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(512), "512 B");
  assert.equal(formatBytes(2048), "2.0 KiB");
  assert.equal(formatBytes(5 * 1024 * 1024), "5.0 MiB");
});

test("返信の数は 1 のときだけ単数形にし、複数形は replies にする", () => {
  assert.deepEqual([0, 1, 2].map(replyCountLabel), ["0 replies", "1 reply", "2 replies"]);
});

test("countLabel_uses_singular_only_for_one", () => {
  assert.equal(countLabel(0, "apple"), "0 apples");
  assert.equal(countLabel(1, "apple"), "1 apple");
  assert.equal(countLabel(2, "apple"), "2 apples");
});

test("commentLabel_marks_file_wide_and_ranges", () => {
  assert.equal(commentLabel({ side: "new", start_line: null, end_line: null }), "Whole file");
  assert.equal(commentLabel({ side: "new", start_line: 3, end_line: 3 }), "New side 3");
  assert.equal(commentLabel({ side: "old", start_line: 4, end_line: 6 }), "Old side 4–6");
});

test("a page comment left at another page or width tells the width to switch to", () => {
  const comment = { page: { url: "/cart", width: 390, places: [] } };
  assert.equal(pageCommentElsewhere(comment, { page: "/cart", width: 390 }), null);
  assert.equal(pageCommentElsewhere(comment, { page: "/cart", width: 1280 }), 390);
  assert.equal(pageCommentElsewhere(comment, { page: "/", width: 390 }), 390);
  assert.equal(pageCommentElsewhere(comment, null), 390);
  assert.equal(pageCommentElsewhere({ page: null }, { page: "/", width: 390 }), null);
});

test("suggestionAllowed_only_on_new_side", () => {
  assert.equal(suggestionAllowed("new"), true);
  assert.equal(suggestionAllowed("old"), false);
});

test("nextHighlightOverride_toggles_one_file_at_a_time", () => {
  // 有効なら off、上限内なら既定に戻し、上限超過ならそのファイルだけ on。
  assert.equal(nextHighlightOverride(true, false), "off");
  assert.equal(nextHighlightOverride(true, true), "off");
  assert.equal(nextHighlightOverride(false, true), null);
  assert.equal(nextHighlightOverride(false, false), "on");
});

test("draftKey_separates_file_and_range", () => {
  const review = "01K5REVIEW";
  const range = { side: "new", start: 3, end: 5 };
  assert.equal(draftKey("f1", null, review), draftKey("f1", null, review));
  assert.notEqual(draftKey("f1", null, review), draftKey("f1", range, review));
  assert.notEqual(draftKey("f1", range, review), draftKey("f1", { ...range, side: "old" }, review));
  assert.notEqual(draftKey("f1", range, review), draftKey("f2", range, review));
});

test("draftKey_separates_reviews_on_the_same_file_and_line", () => {
  const range = { side: "new", start: 3, end: 5 };
  assert.notEqual(draftKey("f1", range, "01K5FIRST"), draftKey("f1", range, "01K5SECOND"));
  assert.notEqual(draftKey("f1", null, "01K5FIRST"), draftKey("f1", null, "01K5SECOND"));
  assert.equal(draftKey("f1", range, "01K5FIRST"), draftKey("f1", { ...range }, "01K5FIRST"));
});

/**
 * @param {FileEntry} file
 * @param {{ id: string, title: string, why: string, watch: string }} [group]
 * @returns {{ file: FileEntry, group: any }}
 */
function entry(file, group = { id: "g1", title: "g1", why: "", watch: "" }) {
  return { file, group };
}

test("buildTree_separates_groups_and_nests_directories", () => {
  const tree = buildTree([
    entry(file("src/a.rs", 1, 1)),
    entry(file("src/sub/b.rs", 2, 2)),
    entry(file("README.md", 3, 3)),
    entry(file("src/c.rs", 4, 4), { id: "g2", title: "g2", why: "", watch: "" }),
  ]);

  assert.equal(tree.length, 2);
  assert.deepEqual(
    tree[0].nodes.map((node) => node.type),
    ["dir", "file"],
  );
  const src = /** @type {import("./model.js").DirNode} */ (tree[0].nodes[0]);
  assert.equal(src.type, "dir");
  assert.equal(src.path, "src");
  assert.deepEqual(
    src.children.map((node) => node.name),
    ["a.rs", "sub"],
  );
  const sub = /** @type {import("./model.js").DirNode} */ (src.children[1]);
  assert.equal(sub.type, "dir");
  assert.equal(sub.path, "src/sub");
  assert.deepEqual(
    sub.children.map((node) => node.name),
    ["b.rs"],
  );
  assert.equal(tree[0].nodes[1].name, "README.md");
  assert.equal(tree[1].group.id, "g2");
  assert.deepEqual(
    tree[1].nodes.map((node) => node.name),
    ["src"],
  );
  const secondSrc = /** @type {import("./model.js").DirNode} */ (tree[1].nodes[0]);
  assert.deepEqual(
    secondSrc.children.map((node) => node.name),
    ["c.rs"],
  );
});

test("buildTree_keeps_input_order_within_a_directory", () => {
  const tree = buildTree([
    entry(file("src/z.rs", 1, 1)),
    entry(file("src/a.rs", 2, 2)),
  ]);

  const src = /** @type {import("./model.js").DirNode} */ (tree[0].nodes[0]);
  assert.deepEqual(
    src.children.map((node) => node.name),
    ["z.rs", "a.rs"],
  );
});

test("placeThreads_attaches_comments_below_their_line", () => {
  const display = toDisplayLines(
    [equal(1, "a"), replace("old", "new"), inserted(9, "x")],
    "unified",
  );
  const comments = [
    { id: "c-old", side: "old", start_line: 5 },
    { id: "c-new", side: "new", start_line: 9 },
  ];

  const placed = placeThreads(display, comments);

  assert.deepEqual(
    (placed.byLine.get(3) || []).map((comment) => comment.id),
    ["c-new"],
  );
  assert.deepEqual(
    (placed.byLine.get(1) || []).map((comment) => comment.id),
    ["c-old"],
  );
  assert.deepEqual(placed.floating, []);
});

test("placeThreads_keeps_file_wide_and_unmatched_comments_floating", () => {
  const display = toDisplayLines([equal(1, "a")], "unified");
  const comments = [
    { id: "c-wide", side: "new", start_line: null, end_line: null },
    { id: "c-missing", side: "new", start_line: 99 },
  ];

  const placed = placeThreads(display, comments);

  assert.equal(placed.byLine.size, 0);
  assert.deepEqual(
    placed.floating.map((comment) => comment.id),
    ["c-wide", "c-missing"],
  );
});

test("placeThreads_preserves_creation_order", () => {
  const display = toDisplayLines([equal(1, "a")], "unified");
  const comments = [
    { id: "c1", side: "new", start_line: 1 },
    { id: "c2", side: "new", start_line: 1 },
  ];

  const placed = placeThreads(display, comments);

  assert.deepEqual(
    (placed.byLine.get(0) || []).map((comment) => comment.id),
    ["c1", "c2"],
  );
});

test("metaItems_shows_manifest_meta_and_computed_stats", () => {
  const review = {
    meta: { author: "ba0918", target: "main..kemi-v1" },
    groups: [{ id: "g1", files: [file("a.rs", 1, 2)] }],
  };

  assert.deepEqual(metaItems(review), [
    { label: "author", value: "ba0918" },
    { label: "target", value: "main..kemi-v1" },
    { label: "Files", value: "1", stat: true },
    { label: "Groups", value: "1", stat: true },
    { label: "Changes", value: "+1 −2", stat: true, counts: { add: 1, del: 2 } },
  ]);
});

test("metaItems_ignores_empty_meta", () => {
  const review = { meta: null, groups: [] };

  assert.deepEqual(metaItems(review), [
    { label: "Files", value: "0", stat: true },
    { label: "Changes", value: "+0 −0", stat: true, counts: { add: 0, del: 0 } },
  ]);
});

test("nextTheme_cycles_through_presets_and_wraps", () => {
  assert.equal(nextTheme("auto"), "light");
  assert.equal(nextTheme("light"), "dark");
  assert.equal(nextTheme("dark"), "solarized-light");
  assert.equal(nextTheme("solarized-light"), "solarized-dark");
  assert.equal(nextTheme("solarized-dark"), "auto");
});

test("resolveTheme_follows_the_system_only_for_auto", () => {
  assert.equal(resolveTheme("auto", true), "dark");
  assert.equal(resolveTheme("auto", false), "light");
  assert.equal(resolveTheme("solarized-light", true), "solarized-light");
  assert.equal(resolveTheme("dark", false), "dark");
});

test("isDarkTheme_marks_dark_presets_only", () => {
  assert.equal(isDarkTheme("dark"), true);
  assert.equal(isDarkTheme("solarized-dark"), true);
  assert.equal(isDarkTheme("light"), false);
  assert.equal(isDarkTheme("solarized-light"), false);
});

test("lineAnchor_prefers_new_side_and_falls_back_to_old", () => {
  const both = /** @type {import("./model.js").DisplayLine} */ (
    /** @type {any} */ ({ newLine: { number: 12 }, oldLine: { number: 4 } })
  );
  assert.deepEqual(lineAnchor(both), { side: "new", number: 12 });

  const oldOnly = /** @type {import("./model.js").DisplayLine} */ (
    /** @type {any} */ ({ newLine: null, oldLine: { number: 4 } })
  );
  assert.deepEqual(lineAnchor(oldOnly), { side: "old", number: 4 });

  const empty = /** @type {import("./model.js").DisplayLine} */ (
    /** @type {any} */ ({ newLine: null, oldLine: null })
  );
  assert.equal(lineAnchor(empty), null);
});

/** @param {object} line @returns {import("./model.js").DisplayLine} */
const displayLine = (line) =>
  /** @type {import("./model.js").DisplayLine} */ (/** @type {any} */ (line));

test("plusSides_offers_both_sides_of_a_replace_row", () => {
  const replace = displayLine({
    kind: "replace",
    oldLine: { number: 4 },
    newLine: { number: 12 },
  });

  assert.deepEqual(plusSides(replace), ["old", "new"]);
});

test("plusSides_offers_only_the_side_the_line_is_on", () => {
  const equal = displayLine({ kind: "equal", oldLine: { number: 4 }, newLine: { number: 12 } });
  assert.deepEqual(plusSides(equal), ["new"]);

  const deleted = displayLine({ kind: "delete", oldLine: { number: 4 }, newLine: null });
  assert.deepEqual(plusSides(deleted), ["old"]);

  const empty = displayLine({ kind: "skip", oldLine: null, newLine: null });
  assert.deepEqual(plusSides(empty), []);
});


test("range_comment_sits_under_last_line", () => {
  const display = toDisplayLines(
    [equal(1, "a"), equal(2, "b"), equal(3, "c"), equal(4, "d")],
    "unified",
  );
  const comments = [{ id: "c1", side: "new", start_line: 2, end_line: 3 }];

  const placed = placeThreads(display, comments);

  assert.deepEqual(
    (placed.byLine.get(2) || []).map((comment) => comment.id),
    ["c1"],
  );
  assert.equal(placed.byLine.get(1), undefined);
});

test("with_row_index_numbers_rows_by_their_place_in_the_whole_file", () => {
  const rows = [
    { kind: "skip", count: 3, from: 0, to: 3 },
    equal(4, "d"),
    replaceAt(5, "o", "n"),
    { kind: "skip", count: 10, from: 5, to: 15 },
    equal(16, "p"),
  ];

  assert.deepEqual(
    withRowIndex(rows).map((row) => row.row),
    [0, 3, 4, 5, 15],
  );
});

test("origin_lines_sit_above_each_change_block_only_when_asked", () => {
  const rows = withRowIndex([equal(1, "a"), replaceAt(2, "o", "n"), equal(3, "c"), inserted(4, "x")]);

  const withOrigin = toDisplayLines(rows, "unified", { origin: true });
  const without = toDisplayLines(rows, "split");

  assert.deepEqual(
    withOrigin.map((line) => line.kind),
    ["equal", "origin", "replace-old", "replace-new", "equal", "origin", "insert"],
  );
  assert.deepEqual(
    withOrigin.filter((line) => line.kind === "origin").map((line) => line.block),
    [1, 3],
  );
  assert.ok(!without.some((line) => line.kind === "origin"));
  assert.deepEqual(
    toDisplayLines(rows, "split", { origin: true }).map((line) => line.kind),
    ["equal", "origin", "replace", "equal", "origin", "insert"],
  );
});

test("nav_stops_at_each_change_block_start", () => {
  const display = toDisplayLines(
    [equal(1, "a"), replaceAt(2, "o", "n"), deleted(3, "d"), equal(4, "b"), inserted(5, "x")],
    "unified",
  );

  assert.deepEqual(navStops(display, []), [1, 5]);
});

test("nav_stops_at_origin_line_when_the_block_has_one", () => {
  const display = toDisplayLines(
    withRowIndex([equal(1, "a"), replaceAt(2, "o", "n")]),
    "unified",
    { origin: true },
  );

  assert.deepEqual(navStops(display, []), [1]);
  assert.equal(display[1].kind, "origin");
});

test("nav_stops_at_first_line_of_a_comment_outside_blocks", () => {
  const display = toDisplayLines(
    [equal(1, "a"), equal(2, "b"), equal(3, "c"), inserted(4, "x")],
    "unified",
  );
  const comments = [{ id: "c1", side: "new", start_line: 2, end_line: 3 }];

  assert.deepEqual(navStops(display, comments), [1, 3]);
});

test("nav_stops_do_not_add_a_stop_for_a_comment_starting_inside_a_block", () => {
  const display = toDisplayLines(
    [equal(1, "a"), inserted(2, "x"), inserted(3, "y"), equal(4, "b")],
    "unified",
  );
  const comments = [{ id: "c1", side: "new", start_line: 3, end_line: 4 }];

  assert.deepEqual(navStops(display, comments), [1]);
});

test("nav_stops_ignore_file_wide_comments", () => {
  const display = toDisplayLines([equal(1, "a"), inserted(2, "x")], "unified");
  const comments = [{ id: "c1", side: "new", start_line: null, end_line: null }];

  assert.deepEqual(navStops(display, comments), [1]);
});

test("mid_file_the_current_stop_is_the_last_one_above_the_baseline_and_n_p_step_one", () => {
  const tops = [100, 400, 900];
  // 基準線は 52 + 48 = 100。止まる場所 0 をちょうど越えたところ。
  const view = { scrollTop: 52, viewportHeight: 800, contentHeight: 4000 };

  assert.equal(navCurrentIndex(tops, view, 48), 0);
  assert.equal(navNextTarget(tops, view, 48), 1);
  assert.equal(navPrevTarget(tops, view, 48), null);
  assert.equal(navPrevTarget(tops, { ...view, scrollTop: 852 }, 48), 1);
});

test("at_maximum_scroll_every_visible_stop_counts_as_reached_and_n_leaves_the_file", () => {
  const tops = [100, 400, 900, 1200, 1500];
  // 末尾までスクロールしきった状態。止まる場所 2..4 は基準線より下だが見えている。
  const view = { scrollTop: 800, viewportHeight: 800, contentHeight: 1600 };

  assert.equal(navCurrentIndex(tops, view, 48), 4);
  assert.equal(navNextTarget(tops, view, 48), null);
  // 2..4 へ送っても末尾で切り詰められて動かない。実際に上へ戻れる 1 が前。
  assert.equal(navPrevTarget(tops, view, 48), 1);
});

test("a_file_too_short_to_scroll_starts_at_the_last_stop_and_n_p_leave_the_file", () => {
  const tops = [0, 120, 240];
  const view = { scrollTop: 0, viewportHeight: 800, contentHeight: 400 };

  assert.equal(navCurrentIndex(tops, view, 48), 2);
  assert.equal(navNextTarget(tops, view, 48), null);
  assert.equal(navPrevTarget(tops, view, 48), null);
});

test("a_stop_exactly_on_the_baseline_is_current_and_p_moves_to_the_one_before_it", () => {
  const tops = [100, 400, 900];
  // 基準線は 352 + 48 = 400。止まる場所 1 の上端とちょうど同じ。
  const view = { scrollTop: 352, viewportHeight: 800, contentHeight: 4000 };

  assert.equal(navCurrentIndex(tops, view, 48), 1);
  assert.equal(navPrevTarget(tops, view, 48), 0);
  assert.equal(navNextTarget(tops, view, 48), 2);
});

test("after_a_shrink_clamps_the_view_the_current_stop_is_still_the_last_one", () => {
  const tops = [100, 400, 900, 1300];
  // 開いていた吹き出しを畳んで全体が縮み、スクロール位置が末尾へ切り詰められた後。
  const clamped = { scrollTop: 567, viewportHeight: 800, contentHeight: 1367 };

  assert.equal(navCurrentIndex(tops, clamped, 48), 3);
  assert.equal(navNextTarget(tops, clamped, 48), null);
});

test("next_file_follows_the_visible_order_across_groups_and_stops_at_the_ends", () => {
  const files = [file("a.rs", 1, 0), file("b.rs", 2, 0), file("c.rs", 3, 0)];
  const navigable = () => true;

  assert.equal(nextFileIndex(files, 0, 1, navigable), 1);
  assert.equal(nextFileIndex(files, 2, 1, navigable), null);
  assert.equal(nextFileIndex(files, 0, -1, navigable), null);
  assert.equal(nextFileIndex(files, 2, -1, navigable), 1);
});

test("next_file_skips_noise_binary_and_files_without_stops_but_not_seen_ones", () => {
  const files = [
    file("a.rs", 1, 0),
    file("Cargo.lock", 5, 5, { noise: true, collapsed: true }),
    file("logo.png", 0, 0, { binary: true }),
    file("moved.rs", 0, 0, { status: "rename" }),
    file("seen.rs", 1, 1, { seen: true }),
  ];
  const navigable = (/** @type {FileEntry} */ entry) => hasStops(entry, [], {});

  assert.equal(nextFileIndex(files, 0, 1, navigable), 4);
  assert.equal(nextFileIndex(files, 4, -1, navigable), 0);
});

test("次のファイルを探すとき、候補の位置も渡す", () => {
  const files = [file("a.rs", 1, 0), file("b.rs", 2, 0), file("c.rs", 3, 0), file("d.rs", 4, 0)];
  /** @type {number[]} */
  const asked = [];
  const navigable = (/** @type {FileEntry} */ entry, /** @type {number} */ index) => {
    asked.push(index);
    return entry === files[index] && index === 2;
  };

  assert.equal(nextFileIndex(files, 0, 1, navigable), 2);
  assert.deepEqual(asked, [1, 2]);
});

test("next_file_counts_a_line_comment_as_a_stop", () => {
  const moved = file("moved.rs", 0, 0, { status: "rename" });

  assert.equal(hasStops(moved, [{ side: "new", start_line: 1, end_line: 1 }], {}), true);
  assert.equal(hasStops(moved, [{ side: "new", start_line: null, end_line: null }], {}), false);
  assert.equal(
    hasStops(file("Cargo.lock", 5, 5, { noise: true, collapsed: true }), [], { "f-Cargo.lock": false }),
    true,
  );
});

test("commit_type_box_splits_a_conventional_subject", () => {
  assert.deepEqual(commitTypeBox("feat: 足す"), { type: "feat", title: "足す" });
  assert.deepEqual(commitTypeBox("fix(ui)!: 直す"), { type: "fix(ui)!", title: "直す" });
});

test("commit_type_box_leaves_other_subjects_alone", () => {
  assert.equal(commitTypeBox("Merge branch 'main'"), null);
  assert.equal(commitTypeBox("Feat: 大文字"), null);
  assert.equal(commitTypeBox("feat:空白なし"), null);
  assert.equal(commitTypeBox("docs(:x"), null);
});

test("status_letter_is_one_character", () => {
  assert.equal(statusLetter("add"), "A");
  assert.equal(statusLetter("delete"), "D");
  assert.equal(statusLetter("rename"), "R");
  assert.equal(statusLetter("modify"), "M");
});

test("skip_row_shows_old_and_new_lines_of_the_range_below_it", () => {
  const rows = [
    { kind: "skip", count: 3, from: 0, to: 3 },
    equal(4, "d"),
    replaceAt(5, "o", "n"),
    inserted(6, "x"),
    { kind: "skip", count: 9, from: 6, to: 15 },
    equal(16, "p"),
  ];

  assert.deepEqual(rangeAfterSkip(rows, 0), {
    old: { start: 4, end: 5 },
    new: { start: 4, end: 6 },
  });
  assert.deepEqual(rangeAfterSkip(rows, 4), {
    old: { start: 16, end: 16 },
    new: { start: 16, end: 16 },
  });
});

test("a_line_inside_a_fold_is_found_in_the_skip_row_that_hides_it", () => {
  const rows = [
    { kind: "skip", count: 3, from: 0, to: 3 },
    equal(4, "d"),
    inserted(5, "x"),
    { kind: "skip", count: 9, from: 5, to: 14 },
    equal(14, "p"),
    { kind: "skip", count: 4, from: 15, to: 19 },
  ];

  assert.equal(skipHidingLine(rows, "new", 2), 0);
  assert.equal(skipHidingLine(rows, "new", 4), -1);
  assert.equal(skipHidingLine(rows, "new", 9), 3);
  assert.equal(skipHidingLine(rows, "old", 9), 3);
  assert.equal(skipHidingLine(rows, "new", 16), 5);
  assert.equal(skipHidingLine(rows, "new", 5), -1);
});

test("skip_row_at_the_end_has_no_range_below_it", () => {
  const rows = [equal(1, "a"), { kind: "skip", count: 9, from: 1, to: 10 }];

  assert.equal(rangeAfterSkip(rows, 1), null);
});

test("skip_row_range_leaves_out_a_side_without_lines", () => {
  const rows = [{ kind: "skip", count: 3, from: 0, to: 3 }, inserted(4, "x")];

  assert.deepEqual(rangeAfterSkip(rows, 0), { old: null, new: { start: 4, end: 4 } });
});

test("split_colors_the_old_side_as_removed_and_the_new_side_as_added", () => {
  assert.deepEqual([sideTone("replace", "old"), sideTone("replace", "new")], ["del", "add"]);
  assert.deepEqual([sideTone("delete", "old"), sideTone("delete", "new")], ["del", "empty"]);
  assert.deepEqual([sideTone("insert", "old"), sideTone("insert", "new")], ["empty", "add"]);
  assert.deepEqual([sideTone("equal", "old"), sideTone("equal", "new")], ["", ""]);
});

test("unified_colors_each_line_by_the_side_it_shows", () => {
  assert.equal(sideTone("replace-old", null), "del");
  assert.equal(sideTone("delete", null), "del");
  assert.equal(sideTone("replace-new", null), "add");
  assert.equal(sideTone("insert", null), "add");
  assert.equal(sideTone("equal", null), "");
});

test("追加と削除の色の役割には + と − の記号を付け、ほかの役割には付けない", () => {
  assert.deepEqual(["add", "del", "empty", ""].map(toneSign), ["+", "−", "", ""]);
});

test("位置の帯は 1 列の行を側の色で、2 列の書き換えの行を追加の色で示す", () => {
  const kinds = ["insert", "replace-new", "replace", "delete", "replace-old", "equal", "skip", "origin"];
  assert.deepEqual(kinds.map(rulerTone), ["add", "add", "add", "del", "del", "", "", ""]);
});

test("位置の帯は描画表示の消したブロックを削除、足したブロックと重ねたブロックを追加の色で示す", () => {
  const marks = ["deleted", "added", "modified", "unchanged"];
  assert.deepEqual(marks.map(blockTone), ["del", "add", "add", ""]);
});

/**
 * @param {string} groupId
 * @param {FileEntry} entry
 */
function inGroup(groupId, entry) {
  return { file: entry, group: { id: groupId } };
}

test("unit_switch_shows_the_first_file_with_the_same_path", () => {
  const entries = [
    inGroup("c1", file("a.rs", 1, 0)),
    inGroup("c2", file("b.rs", 1, 0)),
    inGroup("c3", file("b.rs", 2, 0)),
  ];

  assert.equal(unitSwitchTarget(entries, "b.rs"), 1);
  assert.equal(unitSwitchTarget(entries, "missing.rs"), 0);
  assert.equal(unitSwitchTarget([], "a.rs"), -1);
});

test("unit_switch_lists_final_form_before_per_commit_whatever_the_startup_unit", () => {
  const startedByCommit = [
    { unit: "commit", state: "ready" },
    { unit: "file", state: "building" },
  ];
  const startedByFile = [
    { unit: "file", state: "ready" },
    { unit: "commit", state: "building" },
  ];

  assert.deepEqual(
    unitSwitchOrder(startedByCommit).map((status) => status.unit),
    ["file", "commit"],
  );
  assert.deepEqual(
    unitSwitchOrder(startedByFile).map((status) => status.unit),
    ["file", "commit"],
  );
});

test("origin_jump_goes_to_the_path_at_that_commit", () => {
  const renamed = file("new.rs", 1, 1, { status: "rename", old_path: "old.rs" });
  const entries = [
    inGroup("c1", file("old.rs", 1, 0)),
    inGroup("c2", renamed),
    inGroup("c3", file("new.rs", 1, 0)),
  ];

  assert.equal(originJumpTarget(entries, "c1", { path: "old.rs", side: "new", line: 3 }), 0);
  assert.equal(originJumpTarget(entries, "c3", { path: "new.rs", side: "new", line: 3 }), 2);
  assert.equal(originJumpTarget(entries, "c2", { path: "old.rs", side: "old", line: 7 }), 1);
  assert.equal(originJumpTarget(entries, "c9", { path: "new.rs", side: "new", line: 1 }), -1);
});

test("seen_progress_counts_seen_files_and_marks_done", () => {
  assert.deepEqual(seenProgress([file("a", 1, 0, { seen: true }), file("b", 1, 0)]), {
    seen: 1,
    total: 2,
    done: false,
  });
  assert.deepEqual(seenProgress([file("a", 1, 0, { seen: true })]), { seen: 1, total: 1, done: true });
  assert.deepEqual(seenProgress([]), { seen: 0, total: 0, done: false });
});

test("見張れているときの更新バッジは、更新の通知が来たときだけ Update available で出る", () => {
  const watched = { watcherUnavailable: false, refreshing: false, submitted: false };
  assert.deepEqual(updateBadgeView({ ...watched, updateAvailable: false }), {
    hidden: true,
    label: "Update available",
    short: "Update",
    title: "",
  });
  assert.deepEqual(updateBadgeView({ ...watched, updateAvailable: true }), {
    hidden: false,
    label: "Update available",
    short: "Update",
    title: "",
  });
});

test("見張れないときの更新バッジは、通知が無くても Check for changes で出続け、理由を title に持つ", () => {
  const unwatched = { watcherUnavailable: true, updateAvailable: false, refreshing: false, submitted: false };
  assert.deepEqual(updateBadgeView(unwatched), {
    hidden: false,
    label: "Check for changes",
    short: "Check",
    title: "kemi cannot watch for changes here. Press to load the latest changes.",
  });
  assert.equal(updateBadgeView({ ...unwatched, updateAvailable: true }).hidden, false);
});

test("見張れないときの更新バッジは、再取得の間と submit の後は隠れる", () => {
  const unwatched = { watcherUnavailable: true, updateAvailable: false, refreshing: false, submitted: false };
  assert.equal(updateBadgeView({ ...unwatched, refreshing: true }).hidden, true);
  assert.equal(updateBadgeView({ ...unwatched, submitted: true }).hidden, true);
});

test("ruler_marks_place_changes_and_comments_by_position_and_merge_per_pixel", () => {
  const kinds = ["", "add", "add", "", "del", "note"];
  const offsets = [0, 10, 20, 30, 40, 50, 60];

  const marks = rulerMarks(kinds, offsets, 60);

  assert.deepEqual(marks, [
    { kind: "add", top: 10, bottom: 30 },
    { kind: "del", top: 40, bottom: 50 },
    { kind: "note", top: 50, bottom: 60 },
  ]);
});

test("ruler_marks_stay_bounded_for_huge_files", () => {
  const kinds = new Array(500_000).fill("add");
  const offsets = Array.from({ length: 500_001 }, (_, index) => index * 24);

  const marks = rulerMarks(kinds, offsets, 800);

  assert.ok(marks.length <= 800, `${marks.length} marks`);
  assert.equal(marks[0].top, 0);
  assert.equal(marks[marks.length - 1].bottom, 800);
});

test("keyAction_moves_between_changes_and_toggles_seen", () => {
  assert.deepEqual(keyAction("n", 3, 0), { type: "nav", direction: 1 });
  assert.deepEqual(keyAction("p", 3, 0), { type: "nav", direction: -1 });
  assert.deepEqual(keyAction("v", 3, 0), { type: "seen" });
});

test("開いたスレッドの対象の行は、範囲の前後の決めた行数までを見せ、範囲の中を当たりにする", () => {
  const rows = [
    equal(1, "a"),
    equal(2, "b"),
    equal(3, "c"),
    replaceAt(4, "old 4", "new 4"),
    inserted(5, "new 5"),
    equal(6, "f"),
    equal(7, "g"),
    equal(8, "h"),
  ];
  const comment = { side: "new", start_line: 4, end_line: 5, quote: ["new 4", "new 5"] };

  assert.deepEqual(threadContextLines(rows, comment, 2), [
    { text: "b", tone: "", hit: false },
    { text: "c", tone: "", hit: false },
    { text: "new 4", tone: "add", hit: true },
    { text: "new 5", tone: "add", hit: true },
    { text: "f", tone: "", hit: false },
    { text: "g", tone: "", hit: false },
  ]);
});

test("旧側のコメントの対象の行は旧側の行だけを見て、変更の行を削除の色にする", () => {
  const rows = [equal(1, "a"), deleted(2, "gone"), inserted(2, "added"), equal(3, "c")];
  const comment = { side: "old", start_line: 2, end_line: null, quote: ["gone"] };

  assert.deepEqual(threadContextLines(rows, comment, 1), [
    { text: "a", tone: "", hit: false },
    { text: "gone", tone: "del", hit: true },
    { text: "c", tone: "", hit: false },
  ]);
});

test("行を読んでいないか範囲の行が無ければ、コメントが覚えている対象の行に戻る", () => {
  const comment = { side: "new", start_line: 3, end_line: 4, quote: ["x", "y"] };
  const quoted = [
    { text: "x", tone: "", hit: true },
    { text: "y", tone: "", hit: true },
  ];

  assert.deepEqual(threadContextLines([], comment, 2), quoted);
  assert.deepEqual(threadContextLines([equal(20, "far")], comment, 2), quoted);
  assert.deepEqual(threadContextLines([], { side: "new", start_line: null, end_line: null, quote: ["x"] }, 2), []);
});

test("commented_lines_cover_the_whole_range_on_its_side", () => {
  const display = toDisplayLines(
    [equal(1, "a"), replaceAt(2, "o", "n"), equal(3, "c"), equal(4, "d")],
    "unified",
  );
  const comments = [
    { side: "new", start_line: 2, end_line: 3 },
    { side: "old", start_line: 4, end_line: 4 },
    { side: "new", start_line: null, end_line: null },
  ];

  assert.deepEqual([...commentedLines(display, comments)].sort(), [2, 3, 4]);
});

test("commented_lines_cover_nested_ranges_given_in_any_order", () => {
  const display = toDisplayLines(
    Array.from({ length: 12 }, (_, index) => equal(index + 1, `line ${index + 1}`)),
    "unified",
  );
  // コメントは付けた順に並ぶので、行の順とは限らない。長い範囲の中に短い範囲を付けることもある。
  const comments = [
    { side: "new", start_line: 9, end_line: 9 },
    { side: "new", start_line: 2, end_line: 8 },
    { side: "new", start_line: 3, end_line: 4 },
  ];

  assert.deepEqual(
    [...commentedLines(display, comments)].sort((left, right) => left - right),
    [1, 2, 3, 4, 5, 6, 7, 8],
  );
});

test("submit_summary_counts_comments_suggestions_and_unseen_files", () => {
  const comments = [
    { id: "c1", suggestion: { replacement: "x" } },
    { id: "c2", suggestion: null },
    { id: "c3", suggestion: { replacement: "" } },
  ];
  const files = [file("a", 1, 0, { seen: true }), file("b", 1, 0), file("c", 1, 0)];

  assert.deepEqual(submitSummary(comments, files), {
    comments: 3,
    suggestions: 2,
    seen: 1,
    total: 3,
    unseen: 2,
  });
});

test("comment_badges_to_update_are_the_files_whose_comment_count_changed", () => {
  const first = { id: "c1", group_id: "g1", path: "a.rs", body: "x" };
  const second = { id: "c2", group_id: "g1", path: "b.rs", body: "y" };
  const sameFileInAnotherGroup = { id: "c3", group_id: "g2", path: "a.rs", body: "z" };
  const before = [first, second];

  assert.deepEqual(commentCountChanges(before, [...before, sameFileInAnotherGroup]), [
    { group_id: "g2", path: "a.rs" },
  ]);
  assert.deepEqual(commentCountChanges(before, [second]), [{ group_id: "g1", path: "a.rs" }]);
  assert.deepEqual(commentCountChanges(before, [{ ...first, body: "edited" }, second]), []);
});

test("next_file_order_is_the_drawn_tree_order_when_sorting_by_size", () => {
  const files = [
    file("src/a.txt", 10, 10),
    file("b.txt", 5, 5),
    file("src/c.txt", 1, 1),
    file("crlf.txt", 40, 40),
  ];
  const sorted = filterAndSortFiles(files, { focusOnly: false, sortBySize: true });

  const order = treeOrder(sorted.map((sortedFile) => entry(sortedFile)));

  assert.deepEqual(
    order.map((item) => item.file.path),
    ["crlf.txt", "src/a.txt", "src/c.txt", "b.txt"],
  );
});

test("next_file_order_keeps_files_of_a_group_together_even_if_the_input_splits_them", () => {
  const g1 = { id: "g1", title: "g1", why: "", watch: "" };
  const g2 = { id: "g2", title: "g2", why: "", watch: "" };
  const entries = [
    entry(file("lib/x.rs", 1, 0), g1),
    entry(file("y.rs", 1, 0), g2),
    entry(file("z.rs", 1, 0), g1),
    entry(file("lib/w.rs", 1, 0), g1),
  ];

  assert.deepEqual(
    treeOrder(entries).map((item) => `${item.group.id}:${item.file.path}`),
    ["g1:lib/x.rs", "g1:lib/w.rs", "g1:z.rs", "g2:y.rs"],
  );
});

test("drawing_the_tree_from_its_own_order_draws_the_same_tree", () => {
  const g2 = { id: "g2", title: "g2", why: "", watch: "" };
  const entries = [
    entry(file("src/a.rs", 1, 0)),
    entry(file("b.rs", 1, 0), g2),
    entry(file("README.md", 1, 0)),
    entry(file("src/sub/c.rs", 1, 0)),
    entry(file("src/d.rs", 1, 0)),
  ];

  assert.deepEqual(buildTree(treeOrder(entries)), buildTree(entries));
});

test("a_loaded_file_whose_changes_vanish_on_screen_has_no_stops", () => {
  // 改行コードだけ、または最終行の改行だけの変更。増減数はあっても、表示では変更ブロックが無い。
  const rows = [equal(1, "a"), equal(2, "b"), equal(3, "c")];

  assert.equal(hasLoadedStops(rows, []), false);
  assert.equal(hasLoadedStops(rows, [{ side: "new", start_line: null, end_line: null }]), false);
});

test("a_loaded_file_has_stops_at_a_change_block_or_a_line_comment", () => {
  assert.equal(hasLoadedStops([equal(1, "a"), inserted(2, "x")], []), true);
  assert.equal(
    hasLoadedStops([equal(1, "a"), equal(2, "b")], [{ side: "new", start_line: 2, end_line: 2 }]),
    true,
  );
});

/**
 * 40 行のファイルの全行。`changed` の行番号だけ書き換えにする。
 * @param {number[]} changed
 * @returns {LogicalRow[]}
 */
function fortyLines(changed) {
  return Array.from({ length: 40 }, (_, index) =>
    changed.includes(index + 1)
      ? replaceAt(index + 1, `line${index + 1}`, "changed")
      : equal(index + 1, `line${index + 1}`),
  );
}

/**
 * 畳まれずに出ている行の新側の行番号。
 * @param {LogicalRow[]} rows
 * @returns {number[]}
 */
function shownNewLines(rows) {
  return rows.filter((row) => row.kind !== "skip" && row.new).map((row) => Number(row.new?.number));
}

/**
 * 折りたたみをすべて、ファイル全体の行 `whole` で開いた行。
 * @param {LogicalRow[]} rows
 * @param {LogicalRow[]} whole
 * @returns {LogicalRow[]}
 */
function expandWith(rows, whole) {
  return rows.flatMap((row) =>
    row.kind === "skip" ? whole.slice(Number(row.from), Number(row.to)) : [row],
  );
}

/**
 * 変更の行の間にある折りたたみの数。
 * @param {LogicalRow[]} rows
 * @returns {number}
 */
function foldsBetweenChanges(rows) {
  const changes = rows.flatMap((row, index) => (row.kind === "replace" ? [index] : []));
  return rows
    .slice(changes[0], changes[changes.length - 1])
    .filter((row) => row.kind === "skip").length;
}

test("collapsing_loaded_rows_keeps_context_beside_each_change_and_folds_the_middle", () => {
  const whole = fortyLines([5, 30]);

  const collapsed = collapseLoadedRows(whole, [], 3);

  const shown = shownNewLines(collapsed);
  for (const number of [4, 6, 29, 31]) {
    assert.ok(shown.includes(number), `new line ${number} next to a change is hidden: ${shown}`);
  }
  assert.ok(!shown.includes(18), `the middle of the run is shown: ${shown}`);
  assert.equal(foldsBetweenChanges(collapsed), 1);
});

test("collapsing_loaded_rows_leaves_folds_that_open_to_the_rows_they_hid", () => {
  const whole = fortyLines([5, 30]);

  const collapsed = collapseLoadedRows(whole, [], 3);

  assert.deepEqual(expandWith(collapsed, whole), whole);
  for (const row of collapsed.filter((candidate) => candidate.kind === "skip")) {
    assert.equal(row.count, Number(row.to) - Number(row.from));
  }
});

test("collapsing_loaded_rows_keeps_commented_lines_and_their_neighbours_visible", () => {
  const whole = fortyLines([20]);
  const comments = [{ id: "c1", side: "new", start_line: 1, end_line: 1 }];

  const shown = shownNewLines(collapseLoadedRows(whole, comments, 3));

  for (const number of [1, 2, 17, 18, 19]) {
    assert.ok(shown.includes(number), `new line ${number} is hidden: ${shown}`);
  }
  assert.ok(!shown.includes(10), `the middle of the run is shown: ${shown}`);
});

test("collapsing_loaded_rows_keeps_old_side_commented_lines_visible", () => {
  const whole = fortyLines([20]);
  const comments = [{ id: "c1", side: "old", start_line: 35, end_line: 36 }];

  const collapsed = collapseLoadedRows(whole, comments, 3);

  const shownOld = collapsed
    .filter((row) => row.kind !== "skip" && row.old)
    .map((row) => Number(row.old?.number));
  assert.ok(shownOld.includes(35) && shownOld.includes(36), `old lines 35-36 are hidden: ${shownOld}`);
});

/**
 * @param {number} from
 * @param {number} to
 * @returns {LogicalRow}
 */
function skipRange(from, to) {
  return { kind: "skip", count: to - from, from, to, old_start: from + 1, new_start: from + 1 };
}

test("a_measured_row_keeps_its_height_when_a_fold_above_it_is_expanded", () => {
  const collapsed = [equal(1, "a"), skipRange(1, 5), equal(6, "f")];
  const before = toDisplayLines(withRowIndex(collapsed), "unified");
  // 吹き出しを開いた行。既定より高いまま、展開の後も同じ行に付いていてほしい。
  const heights = [24, 24, 143];
  const expanded = [equal(1, "a"), equal(2, "b"), equal(3, "c"), equal(4, "d"), equal(5, "e"), equal(6, "f")];

  const after = carryHeights(before, heights, toDisplayLines(withRowIndex(expanded), "unified"), 24);

  assert.deepEqual(after, [24, 24, 24, 24, 24, 143]);
});

test("a_measured_row_that_the_rebuild_removed_leaves_no_height_behind", () => {
  const rows = [equal(1, "a"), replaceAt(2, "o", "n"), equal(3, "c")];
  const withOrigin = toDisplayLines(withRowIndex(rows), "unified", { origin: true });
  // 由来の行（開いた理由の分だけ高い）と、その下の書き換えの行。
  const heights = [24, 90, 30, 30, 24];

  const after = carryHeights(withOrigin, heights, toDisplayLines(withRowIndex(rows), "unified"), 24);

  assert.deepEqual(after, [24, 30, 30, 24]);
});

test("the_row_at_the_top_stays_the_anchor_when_the_fold_it_was_in_is_expanded", () => {
  const collapsed = [equal(1, "a"), skipRange(1, 5), equal(6, "f")];
  const before = toDisplayLines(withRowIndex(collapsed), "unified");
  const anchor = { key: displayRowKey(before[1]), row: before[1].row };
  const expanded = [equal(1, "a"), equal(2, "b"), equal(3, "c"), equal(4, "d"), equal(5, "e"), equal(6, "f")];

  const index = anchorIndex(toDisplayLines(withRowIndex(expanded), "unified"), anchor);

  assert.equal(index, 1);
});

test("the_row_at_the_top_is_found_again_after_origin_lines_are_added_above_it", () => {
  const rows = [replaceAt(1, "o", "n"), equal(2, "b"), replaceAt(3, "o3", "n3"), equal(4, "d")];
  const before = toDisplayLines(withRowIndex(rows), "unified");
  const top = before.findIndex((line) => line.newLine?.text === "d");
  const anchor = { key: displayRowKey(before[top]), row: before[top].row };

  const index = anchorIndex(toDisplayLines(withRowIndex(rows), "unified", { origin: true }), anchor);

  assert.equal(toDisplayLines(withRowIndex(rows), "unified", { origin: true })[index].newLine?.text, "d");
});

test("the_row_showing_at_the_top_of_the_viewport_is_the_one_the_position_falls_in", () => {
  const offsets = lineOffsets([24, 143, 24]);

  assert.equal(rowAtOffset(offsets, 0), 0);
  assert.equal(rowAtOffset(offsets, 24), 1);
  assert.equal(rowAtOffset(offsets, 100), 1);
  assert.equal(rowAtOffset(offsets, 167), 2);
  assert.equal(rowAtOffset(offsets, 5_000), 2);
});

test("同じエントリでは横位置を保ち、別エントリへの往復では左端に戻る", async () => {
  const { horizontalEntry } = await import("./model.js");
  const initial = { entry: "a", width: 1400, left: 300 };
  assert.deepEqual(horizontalEntry(initial, "a"), initial);
  assert.deepEqual(horizontalEntry(horizontalEntry(initial, "b"), "a"), { entry: "a", width: 0, left: 0 });
});

test("短い行へ移動しても最大幅は縮まず、長い行で広がっても横位置は動かない", async () => {
  const { measureHorizontal } = await import("./model.js");
  const initial = { entry: "a", width: 1400, left: 300 };
  assert.deepEqual(measureHorizontal(initial, 100, 500), initial);
  assert.deepEqual(measureHorizontal(initial, 1800, 500), { ...initial, width: 1800 });
});

test("リサイズと幅の測り直しでは移動不能な横位置だけ末端に補正する", async () => {
  const { measureHorizontal } = await import("./model.js");
  const initial = { entry: "a", width: 1400, left: 800 };
  assert.deepEqual(measureHorizontal(initial, 100, 900), { ...initial, left: 500 });
  assert.deepEqual(measureHorizontal(initial, 1000, 500, true), { ...initial, width: 1000, left: 500 });
  assert.deepEqual(measureHorizontal(initial, 100, 500, true), { ...initial, width: 100, left: 0 });
});

// ---- 描画表示の止まる場所とコメントの置き場（R-RENDER, R-NAV） ----

/**
 * @param {string} side
 * @param {number} start
 * @param {number} end
 * @param {string} mark
 */
function block(side, start, end, mark) {
  return { side, start, end, mark };
}

/**
 * @param {string} side
 * @param {number} start
 * @param {number} end
 */
function lineComment(side, start, end) {
  return { id: `${side}:${start}-${end}`, side, start_line: start, end_line: end };
}

test("描画表示では、変更の印の付いたブロックの先頭で止まり、印の無いブロックでは止まらない", () => {
  const blocks = [
    block("new", 1, 1, "unchanged"),
    block("new", 3, 4, "added"),
    block("old", 6, 6, "deleted"),
    block("new", 6, 6, "modified"),
    block("new", 8, 8, "unchanged"),
  ];
  assert.deepEqual(renderedStops(blocks, []), [1, 2, 3]);
});

test("描画表示では、コメントの吹き出しの位置でも止まる", () => {
  const blocks = [block("new", 1, 1, "unchanged"), block("new", 3, 3, "unchanged")];
  assert.deepEqual(renderedStops(blocks, [lineComment("new", 3, 3)]), [1]);
});

test("コメントは行レンジに重なる最初のブロックの下に置かれる", () => {
  const blocks = [block("new", 1, 2, "unchanged"), block("new", 3, 5, "added"), block("new", 6, 6, "unchanged")];
  const placed = placeRenderedComments(blocks, [lineComment("new", 4, 4)]);
  assert.deepEqual([...placed.byBlock.keys()], [1]);
  assert.deepEqual(placed.top, []);
});

test("複数のブロックに重なるコメントは最初のブロックの下に置かれる", () => {
  const blocks = [block("new", 1, 2, "unchanged"), block("new", 3, 5, "added"), block("new", 6, 6, "unchanged")];
  const placed = placeRenderedComments(blocks, [lineComment("new", 2, 6)]);
  assert.deepEqual([...placed.byBlock.keys()], [0]);
});

test("どのブロックにも重ならないコメントは直前のブロックの下に置かれる", () => {
  const blocks = [block("new", 1, 1, "unchanged"), block("old", 2, 2, "deleted"), block("new", 4, 4, "unchanged")];
  const placed = placeRenderedComments(blocks, [lineComment("new", 3, 3), lineComment("old", 5, 5)]);
  assert.deepEqual(placed.byBlock.get(0)?.map((comment) => comment.id), ["new:3-3"]);
  assert.deepEqual(placed.byBlock.get(1)?.map((comment) => comment.id), ["old:5-5"]);
});

test("最初のブロックより前のコメントは文書の先頭に置かれ、そこも止まる場所になる", () => {
  const blocks = [block("new", 5, 5, "unchanged")];
  const placed = placeRenderedComments(blocks, [lineComment("new", 1, 2), { id: "w", side: "new", start_line: null, end_line: null }]);
  assert.deepEqual(placed.top.map((comment) => comment.id), ["new:1-2"]);
  assert.deepEqual(placed.floating.map((comment) => comment.id), ["w"]);
  assert.deepEqual(renderedStops(blocks, [lineComment("new", 1, 2)]), [-1]);
});

test("描画表示では、折りたたみの中の行へのコメントはブロックの直下だけに出て、ヘッダの下にはファイル全体のコメントだけが出る", () => {
  const rows = [equal(1, "a"), replaceAt(2, "b", "B"), equal(3, "c"), { ...skip(16), from: 3, to: 19 }, equal(20, "t")];
  const comments = [lineComment("new", 10, 10), { id: "w", side: "new", start_line: null, end_line: null }];
  const blocks = [block("new", 1, 5, "modified"), block("new", 8, 12, "unchanged")];
  const source = placeThreads(toDisplayLines(rows, "unified"), comments);
  const rendered = placeRenderedComments(blocks, comments);
  assert.deepEqual(rendered.byBlock.get(1)?.map((comment) => comment.id), ["new:10-10"]);
  assert.deepEqual(headerComments(source.floating, { kind: "document", blocks }).map((comment) => comment.id), ["w"]);
});

test("ブロックの札を描かない描画表示（画像）では、折りたたみの中の行へのコメントもヘッダの下に出る", () => {
  const rows = [equal(1, "a"), { ...skip(16), from: 1, to: 17 }, equal(18, "t")];
  const comments = [lineComment("new", 10, 10), { id: "w", side: "new", start_line: null, end_line: null }];
  const source = placeThreads(toDisplayLines(rows, "unified"), comments);
  const image = { kind: "image", blocks: [] };
  assert.deepEqual(headerComments(source.floating, image).map((comment) => comment.id), ["new:10-10", "w"]);
});

test("ソース表示では、表示行に無いコメントもヘッダの下に出る", () => {
  const rows = [equal(1, "a"), { ...skip(16), from: 1, to: 17 }, equal(18, "t")];
  const comments = [lineComment("new", 10, 10), { id: "w", side: "new", start_line: null, end_line: null }];
  const source = placeThreads(toDisplayLines(rows, "unified"), comments);
  assert.deepEqual(headerComments(source.floating, null).map((comment) => comment.id), ["new:10-10", "w"]);
});

test("ファイルの表示を空にすると、行も札も描画した文書も残らず、取得中でもない", () => {
  const view = clearedFileView();
  assert.deepEqual(view.rows, []);
  assert.deepEqual(view.display, []);
  assert.equal(view.displayFileId, null);
  assert.equal(view.threads.byLine.size, 0);
  assert.deepEqual(view.threads.floating, []);
  assert.equal(view.rendered, null);
  assert.equal(view.renderedActive, false);
  assert.equal(view.renderedThreads.byBlock.size, 0);
  assert.deepEqual(view.renderedThreads.top, []);
  assert.deepEqual(view.renderedThreads.floating, []);
  assert.deepEqual(view.renderedStops, []);
  assert.equal(view.renderInfo, null);
  assert.equal(view.renderLoading, false);
  assert.equal(view.renderFailure, null);
  assert.equal(view.binary, false);
  assert.equal(view.loading, false);
  assert.deepEqual(view.stops, []);
  assert.equal(view.commented.size, 0);
  assert.equal(view.skipRanges.size, 0);
});

test("ファイルの表示を空にすると入力欄と選択は閉じ、残すと指定したものが残る", () => {
  const editor = { fileId: "f" };
  const selection = { fileId: "f" };
  const closed = clearedFileView();
  assert.equal(closed.editor, null);
  assert.equal(closed.selection, null);
  const kept = clearedFileView({ editor, selection });
  assert.equal(kept.editor, editor);
  assert.equal(kept.selection, selection);
});

test("ファイルの表示を空にした状態は呼ぶたびに別の入れ物になる", () => {
  const first = clearedFileView();
  const second = clearedFileView();
  assert.notEqual(first.threads.byLine, second.threads.byLine);
  assert.notEqual(first.rows, second.rows);
});

test("描画表示のブロックの入力欄は、ファイルか描画の取得中と送信後には開けない", () => {
  const rendered = { blocks: [block("new", 1, 2, "added")] };
  assert.deepEqual(commentableBlock(rendered, 0, { submitted: false, loading: false }), rendered.blocks[0]);
  assert.equal(commentableBlock(rendered, 0, { submitted: false, loading: true }), null);
  assert.equal(commentableBlock(rendered, 0, { submitted: true, loading: false }), null);
  assert.equal(commentableBlock(rendered, 1, { submitted: false, loading: false }), null);
  assert.equal(commentableBlock(null, 0, { submitted: false, loading: false }), null);
});

test("保存の応答が届いたとき、送ってから何も書き換えていない入力欄は閉じる", () => {
  const editor = { body: "b", suggestion: "s", suggestionOn: true };
  assert.equal(closesAfterSave(sentEditor(editor), editor), true);
});

test("保存中に本文・suggestion・その切り替えのどれかを書き換えた入力欄は閉じない", () => {
  for (const change of [{ body: "b2" }, { suggestion: "s2" }, { suggestion: "" }, { suggestionOn: false }]) {
    const editor = { body: "b", suggestion: "s", suggestionOn: true };
    const sent = sentEditor(editor);
    Object.assign(editor, change);
    assert.equal(closesAfterSave(sent, editor), false, JSON.stringify(change));
  }
});

test("保存中に別の入力欄へ替わっていたら、送った入力欄と同じ中身でも閉じない", () => {
  const editor = { body: "b", suggestion: "", suggestionOn: false };
  assert.equal(closesAfterSave(sentEditor(editor), { ...editor }), false);
  assert.equal(closesAfterSave(sentEditor(editor), null), false);
  assert.equal(closesAfterSave(sentEditor(null), editor), false);
});

test("描画表示で行を指定して移ると、その行を含むブロックへ移る", () => {
  const blocks = [block("new", 1, 2, "unchanged"), block("new", 4, 6, "added")];
  assert.deepEqual(renderedLineJump(blocks, { side: "new", line: 5 }), { view: "rendered", block: 1 });
});

test("ブロックを持たない描画表示（画像）で行を指定して移ると、ソース表示で移る", () => {
  assert.deepEqual(renderedLineJump([], { side: "new", line: 3 }), { view: "source" });
});

test("ブロックのある描画表示で、どのブロックにも含まれない行へは描画表示のまま移らない", () => {
  const blocks = [block("new", 1, 2, "unchanged"), block("new", 4, 6, "added")];
  assert.deepEqual(renderedLineJump(blocks, { side: "new", line: 3 }), { view: "rendered", block: -1 });
});

test("r は描画表示とソース表示の切り替え", () => {
  assert.deepEqual(keyAction("r", 3, 0), { type: "rendered" });
});

// 狭い画面のタップの選択（R-NARROW）。表示中の行番号は、タップした側で画面に出ている行の集合。
const shownNew = new Set([1, 2, 3, 4, 5, 10, 11, 12]);

test("選択が無いときのタップは、その行だけの選択になる", () => {
  assert.deepEqual(tapSelection(null, { side: "new", number: 3 }, shownNew), {
    side: "new",
    start: 3,
    end: 3,
    anchor: 3,
  });
});

test("同じ側で表示中の連続した別の行のタップは、2 行を両端とする範囲になる", () => {
  const first = tapSelection(null, { side: "new", number: 5 }, shownNew);
  assert.deepEqual(tapSelection(first, { side: "new", number: 2 }, shownNew), {
    side: "new",
    start: 2,
    end: 5,
    anchor: 5,
  });
});

test("反対側の行のタップは、その行だけの新しい選択になる", () => {
  const first = tapSelection(null, { side: "new", number: 3 }, shownNew);
  assert.deepEqual(tapSelection(first, { side: "old", number: 4 }, new Set([4])), {
    side: "old",
    start: 4,
    end: 4,
    anchor: 4,
  });
});

test("折りたたみをまたぐ行のタップは、その行だけの新しい選択になる", () => {
  const first = tapSelection(null, { side: "new", number: 5 }, shownNew);
  assert.deepEqual(tapSelection(first, { side: "new", number: 11 }, shownNew), {
    side: "new",
    start: 11,
    end: 11,
    anchor: 11,
  });
});

test("範囲があるときの 3 つ目の行のタップは、その行だけの新しい選択になる", () => {
  const range = { side: "new", start: 2, end: 5, anchor: 5 };
  assert.deepEqual(tapSelection(range, { side: "new", number: 3 }, shownNew), {
    side: "new",
    start: 3,
    end: 3,
    anchor: 3,
  });
});

test("同じ行の再タップは選択を解除する", () => {
  const first = tapSelection(null, { side: "new", number: 3 }, shownNew);
  assert.equal(tapSelection(first, { side: "new", number: 3 }, shownNew), null);
});

test("表示中の行番号は、指定した側の行を持つ表示行から集め、折りたたみの中は含まない", () => {
  const display = toDisplayLines(
    withRowIndex([
      equal(1, "a"),
      { kind: "skip", count: 3, from: 1, to: 4 },
      deleted(5, "gone"),
      equal(6, "b"),
    ]),
    "unified",
  );
  assert.deepEqual([...shownLineNumbers(display, "new")], [1, 6]);
  assert.deepEqual([...shownLineNumbers(display, "old")], [1, 5, 6]);
});

// 描画に使う実効値（R-NARROW）。狭い画面は 1 列と狭い画面用の折返し、広い画面は state の値。
test("狭い画面では表示モードが 1 列で、折返しは狭い画面用の値になる", () => {
  assert.deepEqual(
    effectiveDisplay({ narrow: true, mode: "split", wrap: false, narrowWrap: true }),
    { mode: "unified", wrap: true },
  );
});

test("広い画面では覚えている表示モードと折返しをそのまま使う", () => {
  assert.deepEqual(
    effectiveDisplay({ narrow: false, mode: "split", wrap: false, narrowWrap: true }),
    { mode: "split", wrap: false },
  );
});

// エージェントとの往復（agent-channel.md）の、submit の確認の未渡しの件数。
test("submit の確認には、往復しているレビューでだけ未渡しの件数を出す", () => {
  assert.equal(unhandedNotice({ called: false, status: "not-connected", unhanded: 3 }), null);
  assert.equal(unhandedNotice({ called: true, status: "working", unhanded: 0 }), null);
  assert.match(unhandedNotice({ called: true, status: "working", unhanded: 1 }) ?? "", /\b1\b/);
  assert.match(unhandedNotice({ called: true, status: "waiting", unhanded: 3 }) ?? "", /\b3\b/);
});

test("clampSidePaneWidth_keeps_the_side_pane_between_200px_and_half_of_the_layout", () => {
  assert.equal(clampSidePaneWidth(120, 1400), 200);
  assert.equal(clampSidePaneWidth(360, 1400), 360);
  assert.equal(clampSidePaneWidth(900, 1400), 640);
  assert.equal(clampSidePaneWidth(900, 1000), 500);
});

test("clampSidePaneWidth_never_goes_below_the_minimum_on_a_small_layout", () => {
  assert.equal(clampSidePaneWidth(360, 300), 200);
});

test("sidePaneDefaultWidth_gives_the_file_tree_more_room_than_the_explanation_contents", () => {
  assert.equal(sidePaneDefaultWidth("explanation"), 260);
  assert.equal(sidePaneDefaultWidth("code"), 286);
  assert.equal(sidePaneDefaultWidth("page"), 286);
});

test("sidePaneKeyWidth_moves_by_20px_with_arrows_and_jumps_to_the_ends_with_home_and_end", () => {
  assert.equal(sidePaneKeyWidth("ArrowLeft", 300, 1400), 280);
  assert.equal(sidePaneKeyWidth("ArrowRight", 300, 1400), 320);
  assert.equal(sidePaneKeyWidth("Home", 300, 1400), 200);
  assert.equal(sidePaneKeyWidth("End", 300, 1400), 640);
  assert.equal(sidePaneKeyWidth("ArrowLeft", 200, 1400), 200);
});

test("sidePaneKeyWidth_ignores_keys_that_do_not_resize", () => {
  assert.equal(sidePaneKeyWidth("Enter", 300, 1400), null);
});

test("editing a comment that has a suggestion starts from that suggestion", () => {
  const comment = { quote: ["old a", "old b"], suggestion: { replacement: "new a" } };
  assert.equal(editingSuggestionText(comment), "new a");
});

test("editing a comment without a suggestion starts the suggestion from the commented lines", () => {
  const comment = { quote: ["line a", "line b"], suggestion: null };
  assert.equal(editingSuggestionText(comment), "line a\nline b");
});

test("the final state of a commit range says it is the diff from the merge base", () => {
  assert.equal(mergeBaseNote("HEAD~8...HEAD", "file"), "from the merge base of HEAD~8 and HEAD");
});

test("per-commit groups and reviews without group units carry no merge base note", () => {
  assert.equal(mergeBaseNote("fix: something", "commit"), null);
  assert.equal(mergeBaseNote("Working tree changes", null), null);
});

test("the key list names exactly the keys that have an action", () => {
  const listed = new Set(KEY_HELP.flatMap((row) => row.keys));
  for (let code = 0x21; code < 0x7f; code += 1) {
    const key = String.fromCharCode(code);
    assert.equal(listed.has(key), keyAction(key, 3, 1).type !== "none", `key ${key}`);
  }
});

// ツリーの見えている項目の並び。0: グループ（開）、1: ディレクトリ（開、親 0）、2: ファイル（親 1）、
// 3: ディレクトリ（畳、親 0）、4: ファイル（親 0）。
const treeRows = [
  { head: true, open: true, parent: -1 },
  { head: true, open: true, parent: 0 },
  { head: false, open: false, parent: 1 },
  { head: true, open: false, parent: 0 },
  { head: false, open: false, parent: 0 },
];

test("up and down arrows move through the visible tree items and stop at the ends", () => {
  assert.deepEqual(treeKeyMove("ArrowDown", treeRows, 1), { type: "focus", index: 2 });
  assert.deepEqual(treeKeyMove("ArrowUp", treeRows, 1), { type: "focus", index: 0 });
  assert.deepEqual(treeKeyMove("ArrowDown", treeRows, 4), { type: "none" });
  assert.deepEqual(treeKeyMove("ArrowUp", treeRows, 0), { type: "none" });
});

test("Home and End move to the first and the last tree item", () => {
  assert.deepEqual(treeKeyMove("Home", treeRows, 3), { type: "focus", index: 0 });
  assert.deepEqual(treeKeyMove("End", treeRows, 1), { type: "focus", index: 4 });
});

test("the right arrow opens a folded heading and enters an open one", () => {
  assert.deepEqual(treeKeyMove("ArrowRight", treeRows, 3), { type: "toggle" });
  assert.deepEqual(treeKeyMove("ArrowRight", treeRows, 1), { type: "focus", index: 2 });
  assert.deepEqual(treeKeyMove("ArrowRight", treeRows, 2), { type: "none" });
});

test("the left arrow folds an open heading and otherwise moves to the parent heading", () => {
  assert.deepEqual(treeKeyMove("ArrowLeft", treeRows, 1), { type: "toggle" });
  assert.deepEqual(treeKeyMove("ArrowLeft", treeRows, 2), { type: "focus", index: 1 });
  assert.deepEqual(treeKeyMove("ArrowLeft", treeRows, 3), { type: "focus", index: 0 });
  assert.deepEqual(treeKeyMove("ArrowLeft", [{ head: false, open: false, parent: -1 }], 0), { type: "none" });
});

test("other keys leave the tree alone", () => {
  assert.deepEqual(treeKeyMove("j", treeRows, 1), { type: "none" });
});

test("the right column widens with ArrowLeft, narrows with ArrowRight and jumps to its limits with Home and End", () => {
  assert.equal(rightColumnKeyWidth("ArrowLeft", 420, 320, 960), 440);
  assert.equal(rightColumnKeyWidth("ArrowRight", 420, 320, 960), 400);
  assert.equal(rightColumnKeyWidth("ArrowRight", 330, 320, 960), 320);
  assert.equal(rightColumnKeyWidth("Home", 420, 320, 960), 320);
  assert.equal(rightColumnKeyWidth("End", 420, 320, 960), 960);
  assert.equal(rightColumnKeyWidth("Enter", 420, 320, 960), null);
});

/** @param {RecentCache<string, number>} cache */
const cachedKeys = (cache) => [...cache.keys()];

test("the recent cache drops the least recently used entries once the total weight passes the limit", () => {
  const cache = new RecentCache(10, (value) => value);
  cache.set("a", 4).set("b", 4);
  assert.equal(cache.get("a"), 4);
  cache.set("c", 4);
  assert.deepEqual(cachedKeys(cache), ["a", "c"]);
  assert.equal(cache.has("b"), false);
});

test("the recent cache keeps what the caller marks as kept and what is held, and the entry just stored", () => {
  let shown = "a";
  const cache = new RecentCache(5, (value) => value, () => [shown]);
  cache.set("a", 4).set("b", 4);
  assert.deepEqual(cachedKeys(cache), ["a", "b"], "the shown entry and the entry just stored stay over the limit");
  const release = cache.hold("b");
  shown = "c";
  cache.set("c", 4);
  assert.deepEqual(cachedKeys(cache), ["b", "c"], "a held entry stays; the entry no longer shown goes");
  release();
  cache.set("d", 1);
  assert.deepEqual(cachedKeys(cache), ["c", "d"], "once released, the held entry can go");
});

test("the recent cache keeps the given number of most recently used entries whatever they weigh", () => {
  /** @type {RecentCache<string, number>} */
  const cache = new RecentCache(5, (value) => value, () => [], 2);
  cache.set("a", 9).set("b", 9);
  assert.deepEqual(cachedKeys(cache), ["a", "b"]);
  cache.get("a");
  cache.set("c", 1);
  assert.deepEqual(cachedKeys(cache), ["a", "c"], "the entry used last stays with the one just stored");
});

test("the recent cache counts a replaced entry once, by its new weight", () => {
  const cache = new RecentCache(10, (value) => value);
  cache.set("a", 3).set("b", 3).set("a", 6);
  assert.deepEqual(cachedKeys(cache), ["b", "a"]);
  cache.set("c", 1);
  assert.deepEqual(cachedKeys(cache), ["b", "a", "c"]);
  cache.clear();
  assert.equal(cache.size, 0);
  cache.set("d", 10);
  assert.deepEqual(cachedKeys(cache), ["d"]);
});
