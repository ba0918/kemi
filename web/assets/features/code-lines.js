// @ts-check
// 抜粋と図の要素から開くコードの、保存した行といまの行の比べ方と、移る前の範囲の確かめ（R-EXPLANATION-LINES）。
// 比べる相手は、この画面が読み込んだコードの一覧で解決した参照の、いまの内容。
import * as api from "../api.js";
import { state, currentUnit, fileCacheKey } from "../state.js";
import {
  resolveCodeReference,
  sameSavedLines,
  MISSING_LINES,
  UNREADABLE_LINES,
} from "../explanation-model.js";

/** @typedef {import('../content-types.js').LineReference} LineReference */
/** @typedef {import('../content-types.js').SavedLine} SavedLine */

/** サーバが行を返せない理由を、画面の一覧で解決できないときと同じ言い方にする。 */
/** @type {Record<string, string>} */
const SERVER_REASONS = {
  "referenced content cannot be read": UNREADABLE_LINES,
  "line range is outside this display version": MISSING_LINES,
  "referenced side is absent": "The requested side is absent.",
};

/**
 * 読み込みごとの、参照の範囲のいまの行。会話パネルは描き直すたびに抜粋を作り直すので、控えが無いと
 * 描き直しのたびに読み直す。断られた応答も控える（同じ読み込みの間は同じ理由で断られる）。
 * @type {Map<string, Promise<SavedLine[]>>}
 */
const currentLines = new Map();

/** コードの一覧を取り込み直したら呼ぶ。同じ表示の版でも、取り込み直すと内容を読み直す。 */
export function forgetCurrentLines() {
  currentLines.clear();
}

/** @param {string|null} unit */
export function reviewForUnit(unit) {
  return unit === currentUnit() ? state.review : state.reviews.get(/** @type {string} */ (unit));
}

/**
 * 画面の一覧で参照を解決する。行数が分かっていれば範囲もここで確かめる。
 * @param {LineReference} reference
 */
function resolveInScreen(reference) {
  const review = reviewForUnit(reference.unit);
  const whole = resolveCodeReference(
    { ...reference, start_line: null, end_line: null },
    review,
    state.codeToken,
  );
  if (!whole.entry) {
    return whole;
  }
  return resolveCodeReference(reference, review, state.codeToken, state.cache.get(fileCacheKey(whole.entry)));
}

/**
 * @param {{id: string}} file
 * @param {LineReference} reference
 */
function readCurrentLines(file, reference) {
  const key = [state.codeToken, file.id, reference.side, reference.start_line, reference.end_line].join("\0");
  let lines = currentLines.get(key);
  if (!lines) {
    lines = api.getLines(file.id, reference).then((response) => response.lines);
    currentLines.set(key, lines);
  }
  return lines;
}

/** @param {unknown} error */
function screenReason(error) {
  const message = error instanceof Error ? error.message : String(error);
  return SERVER_REASONS[message] ?? message;
}

/**
 * 保存した行が、画面のいまの内容と違うか。解決できない・片側が無い・範囲が行数を超えるときは、
 * 違うものとして理由を添える。
 * @param {LineReference} reference
 * @param {SavedLine[]} saved
 * @returns {Promise<import('../content-types.js').LineStatus>}
 */
export async function checkSavedLines(reference, saved) {
  const resolved = resolveInScreen(reference);
  if (!resolved.entry) {
    return { outdated: true, reason: resolved.reason };
  }
  try {
    const current = await readCurrentLines(resolved.entry.file, reference);
    return { outdated: !sameSavedLines(saved, current), reason: null };
  } catch (error) {
    return { outdated: true, reason: screenReason(error) };
  }
}

/**
 * 参照で Code の見方へ移る前の確かめ。行数が null のエントリでも内容を読んで範囲を確かめる。
 * @param {any} reference ブロックの参照（全ファイル参照を含む）か、抜粋・要素の参照
 * @returns {Promise<{entry: any, reason: string|null}>}
 */
export async function confirmReference(reference) {
  const resolved = resolveInScreen(reference);
  if (!resolved.entry || reference.start_line === null) {
    return resolved;
  }
  const data = state.cache.get(fileCacheKey(resolved.entry));
  const total = data?.[`${reference.side}_total`] ?? resolved.entry.file[`${reference.side}_lines`];
  if (Number.isInteger(total)) {
    return resolved;
  }
  try {
    await readCurrentLines(resolved.entry.file, reference);
    return resolved;
  } catch (error) {
    return { entry: null, reason: screenReason(error) };
  }
}
