// @ts-check
// 抜粋と図の要素から開くコードの、保存した行といまの行の比べ方と、移る前の範囲の確かめ（R-EXPLANATION-LINES）。
// 比べる相手は、この画面が読み込んだコードの一覧で解決した参照の、いまの内容。
import * as api from "../api.js";
import { state, currentUnit, fileCacheKey } from "../state.js";
import {
  resolveCodeReference,
  sameSavedLines,
  keepsLinesFailure,
  linesFailureReason,
  readsLinesAtMove,
} from "../explanation-model.js";

/** @typedef {import('../content-types.js').LineReference} LineReference */
/** @typedef {import('../content-types.js').SavedLine} SavedLine */

/**
 * 読み込みごとの、参照の範囲のいまの行。会話パネルは描き直すたびに抜粋を作り直すので、控えが無いと
 * 描き直しのたびに読み直す。失敗は断られた応答だけを控える（`keepsLinesFailure`）。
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
 * @param {{fresh?: boolean}} [options] fresh なら控えを使わずに読み、控えも読んだ結果に替える
 */
function readCurrentLines(file, reference, { fresh = false } = {}) {
  const key = [state.codeToken, file.id, reference.side, reference.start_line, reference.end_line].join("\0");
  const known = fresh ? undefined : currentLines.get(key);
  if (known) {
    return known;
  }
  /** @type {Promise<SavedLine[]>} */
  const lines = api.getLines(file.id, reference).then(
    (response) => response.lines,
    (error) => {
      if (!keepsLinesFailure(error) && currentLines.get(key) === lines) {
        currentLines.delete(key);
      }
      throw error;
    },
  );
  currentLines.set(key, lines);
  return lines;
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
    return { outdated: true, reason: linesFailureReason(error) };
  }
}

/**
 * 参照で Code の見方へ移る前の確かめ。行数が null のエントリでも、表示のときに読んだ控えを使わず、
 * 移る時点の内容を読んで範囲を確かめる。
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
  if (!readsLinesAtMove(reference, total)) {
    return resolved;
  }
  try {
    await readCurrentLines(resolved.entry.file, reference, { fresh: true });
    return resolved;
  } catch (error) {
    return { entry: null, reason: linesFailureReason(error) };
  }
}
