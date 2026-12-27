// page.js はページに差し込む 1 つのスクリプトで、モジュールを import できない。そこで判断を live-model.js の純粋な
// 関数として書いて試し、page.js には同じ関数の写しを置く。写しが離れないよう、ここで中身の一致を確認する。

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { inlinedSheet, samePageView } from "../assets/live-model.js";

const page = readFileSync(new URL("./page.js", import.meta.url), "utf8");

/** 行頭の空白を除いた行（page.js の写しは即時関数の中で字下げしている）。 */
const lines = (/** @type {string} */ text) => text.split("\n").map((line) => line.trimStart()).join("\n");

/** @param {Function} fn */
function assertCopied(fn) {
  assert.ok(lines(page).includes(lines(fn.toString())), `page.js does not have the same ${fn.name} as live-model.js`);
}

test("page.js has the same pure functions as live-model.js", () => {
  assertCopied(samePageView);
  assertCopied(inlinedSheet);
});
