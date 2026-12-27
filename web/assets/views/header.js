// @ts-check
// 上部バー（題、meta、グループ単位、進捗、表示の切り替えの押された状態）、更新バッジ、
// 送信のボタン。

import { actions } from "../actions.js";
import { button, dom, el, focusKeyWithin, restoreFocusKey, textEl } from "../dom.js";
import { currentUnit, displayMode, displayWrap, state } from "../state.js";
import { countLabel, metaItems, seenProgress, unitLabel, unitSwitchOrder, updateBadgeView } from "../model.js";

export function renderHeader() {
  const review = state.review;
  const title = review ? review.title : "kemi";
  dom.title.textContent = title;
  dom.detailsTitle.textContent = title;
  dom.sheetTitle.textContent = title;
  const subtitle = review ? review.subtitle : "";
  dom.subtitle.textContent = subtitle || "";
  dom.subtitle.hidden = !subtitle;
  dom.sheetSubtitle.textContent = subtitle || "";
  dom.sheetSubtitle.hidden = !subtitle;
  dom.meta.textContent = "";
  dom.notes.textContent = "";
  // 狭い画面では subtitle と meta を表示設定から開くシートに入れる（R-NARROW）。同じ中身を
  // シートにも描き、どちらを見せるかは CSS の狭い画面の規則が決める。
  dom.sheetMeta.textContent = "";
  dom.sheetNotes.textContent = "";
  if (review) {
    for (const item of metaItems(review)) {
      if (item.stat) {
        dom.meta.append(metaStat(item));
        dom.sheetMeta.append(metaStat(item));
      } else {
        dom.notes.append(textEl("dt", "", item.label), textEl("dd", "", item.value));
        dom.sheetNotes.append(textEl("dt", "", item.label), textEl("dd", "", item.value));
      }
    }
  }
  renderUnitSwitch();
  renderProgress();
  renderUpdateBadge();
  dom.commentCount.textContent = String(state.allComments.length);
  dom.btnComments.setAttribute(
    "aria-label",
    `Conversation (${countLabel(state.allComments.length, "comment")})`,
  );
  dom.btnUnified.setAttribute("aria-pressed", String(displayMode() === "unified"));
  dom.btnSplit.setAttribute("aria-pressed", String(displayMode() === "split"));
  dom.btnWrap.setAttribute("aria-pressed", String(displayWrap()));
  dom.menuWrap.setAttribute("aria-pressed", String(displayWrap()));
  dom.chipFocus.setAttribute("aria-pressed", String(state.focusOnly));
  dom.menuFocus.setAttribute("aria-pressed", String(state.focusOnly));
  dom.chipSort.setAttribute("aria-pressed", String(state.sortBySize));
  dom.menuSort.setAttribute("aria-pressed", String(state.sortBySize));
  dom.menuComments.setAttribute("aria-pressed", String(state.narrowComments));
}

/**
 * 集計値の 1 項目。増減は、ツリーと同じ追加と削除の色で分ける。
 * @param {import("../model.js").MetaItem} item
 * @returns {HTMLElement}
 */
function metaStat(item) {
  const span = el("span");
  span.append(textEl("b", "", item.label));
  if (item.counts) {
    const counts = el("span", "st");
    counts.append(textEl("span", "p", `+${item.counts.add}`), " ", textEl("span", "m", `−${item.counts.del}`));
    span.append(counts);
  } else {
    span.append(document.createTextNode(item.value));
  }
  return span;
}

/** コミット範囲だけに出す「最終形 | コミットごと」の切り替え（R-UNIT）。 */
export function renderUnitSwitch() {
  const focusKey = focusKeyWithin(dom.unitSwitch);
  dom.unitSwitch.textContent = "";
  dom.unitSwitch.hidden = state.units.length === 0 || state.view !== 'code';
  for (const status of unitSwitchOrder(state.units)) {
    const unit = String(status.unit);
    const item = button("unit-button");
    const pending = state.pendingUnit && state.pendingUnit.unit === unit;
    let label = unitLabel(unit);
    if (status.state === "failed") {
      label = `${label} (failed)`;
      item.classList.add("failed");
      item.title = `could not create: ${status.error || ""} (click to see the reason and retry)`;
    } else if (status.state === "building" && pending) {
      label = `${label} (loading…)`;
    }
    item.textContent = label;
    item.dataset.focusKey = `unit:${unit}`;
    item.setAttribute("aria-pressed", String(unit === currentUnit()));
    item.addEventListener("click", () => actions.switchUnit(unit, null));
    dom.unitSwitch.append(item);
  }
  restoreFocusKey(dom.unitSwitch, focusKey);
}

/**
 * 上部の、表示中のグループ単位の見たの進捗（R-SEEN）。`--live` のページの見方の間は出さない（live.md の R-PAGE-MODE）。
 * どこから描き直されても戻らないよう、ここで決める。
 */
export function renderProgress() {
  const progress = seenProgress(state.entries.map((entry) => entry.file));
  dom.progress.hidden = !state.review || progress.total === 0 || state.live !== null || state.view !== 'code';
  dom.progressBar.style.width = `${progress.total ? (progress.seen / progress.total) * 100 : 0}%`;
  dom.progressText.textContent = `Seen ${progress.seen} / ${progress.total}`;
  dom.finishSummary.textContent = `${dom.progressText.textContent} · Comments ${state.allComments.length}`;
}

/** 更新バッジ。見張れないサーバでは、再取得の入口として出し続ける（serve.md の R-LIVE）。 */
export function renderUpdateBadge() {
  const badge = updateBadgeView({
    updateAvailable: state.updateAvailable,
    watcherUnavailable: state.review?.watcher_unavailable === true,
    refreshing: state.refreshing,
    submitted: state.submitted,
  });
  dom.updateBadge.hidden = badge.hidden;
  dom.updateBadge.textContent = badge.label;
  dom.updateBadge.dataset.short = badge.short;
  dom.updateBadge.title = badge.title;
}

/** 送信後は承認と変更要求のボタンを押せなくする（R-SUBMIT）。 */
export function renderSubmitButtons() {
  dom.btnFinish.disabled = state.submitted;
  dom.submitApproved.disabled = state.submitted;
  dom.submitChanges.disabled = state.submitted;
}
