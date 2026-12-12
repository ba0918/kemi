// @ts-check
// テーマの適用と切り替え。

import { actions } from "../actions.js";
import { invalidateHorizontalWidth } from "./horizontal-scroll.js";
import { dom } from "../dom.js";
import { currentEntry, state } from "../state.js";
import { saveTheme } from "../storage.js";
import { THEME_LABELS, isDarkTheme, nextTheme, resolveTheme } from "../model.js";
import { scheduleRender } from "./display.js";
import { selectEntry } from "./files.js";
import { refreshPartHighlights } from './parts.js';

export function applyTheme() {
  invalidateHorizontalWidth();
  const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  const resolved = resolveTheme(state.theme, prefersDark);
  const dark = isDarkTheme(resolved);
  const changed = state.dark !== dark;
  state.dark = dark;
  state.rulerDirty = true;
  document.documentElement.dataset.theme = resolved;
  if (changed) refreshPartHighlights();
  const current =
    THEME_LABELS[state.theme] || THEME_LABELS.auto;
  const next = THEME_LABELS[nextTheme(state.theme)] || "";
  dom.btnTheme.title = `Theme: ${current} (click for ${next})`;
  for (const label of [dom.themeLabel, dom.menuThemeLabel]) {
    label.textContent = `Theme: ${current}`;
  }
  dom.menuTheme.title = `click for ${next}`;
  if (changed && !state.submitted) {
    state.cache.clear();
    const entry = currentEntry();
    if (entry) {
      // テーマ切替は表示色の再取得だけ。入力中のエディタは閉じない。
      // 表示中のファイルを読み終えてから。開いているスレッドが同じファイルなら読み直さずに済む。
      void selectEntry(entry, { scrollTop: false, keepEditor: true }).then(() =>
        actions.reloadThreadLines(),
      );
    } else {
      actions.reloadThreadLines();
    }
  } else if (!changed) {
    // 明暗が同じでもプリセットが変われば追加・削除の色が変わる。位置の帯を描き直す。
    scheduleRender();
  }
}

export function stepTheme() {
  state.theme = nextTheme(state.theme);
  saveTheme(state.theme);
  applyTheme();
}

export function onSystemThemeChange() {
  if (state.theme === "auto") {
    applyTheme();
  }
}
