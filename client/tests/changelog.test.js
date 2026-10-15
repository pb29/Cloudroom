import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseYamlLite, launchChangelogEntries, changelogArticle, overscrollStep, newOverscroll, WHEEL_GAP, HINT_AT, SWITCH_AFTER, HINT_ANIM } from "../src/changelog.js";

test("bundled YAML retains every release with the version field", () => {
  const raw = readFileSync(new URL("../changelog.yaml", import.meta.url), "utf8");
  const entries = parseYamlLite(raw).changelog;
  assert.equal(entries.length, [...raw.matchAll(/^  - /gm)].length);
  assert.equal(entries.some(entry => "name" in entry), false);
  assert.equal(entries.filter(entry => entry.version).length, [...raw.matchAll(/^    version:/gm)].length);
});

test("launch notes require the running version and its launch flag", () => {
  const entries = [
    { version: "v0.1.5", showAfterLaunch: true },
    { version: "v0.1.4", showAfterLaunch: true },
    { version: "v0.1.4", showAfterLaunch: false },
    { tagline: "No version", showAfterLaunch: true },
  ];
  assert.deepEqual(launchChangelogEntries(entries, "0.1.4"), [entries[1]]);
  assert.deepEqual(launchChangelogEntries(entries, "0.1.3"), []);
});

test("끝에서 스크롤을 5번 하면 안내가 뜨고, 안내 애니메이션이 끝난 뒤 5번 더 하면 버전이 바뀐다", () => {
  const state = newOverscroll();
  let now = 0;
  const step = () => overscrollStep(state, 1, now += WHEEL_GAP + 10, true, true);
  const first = Array.from({ length: HINT_AT }, step);
  assert.deepEqual(first.map(result => result.hint), [0, 0, 0, 0, 1]);
  // 안내가 나타나는 동안에는 세지 않는다.
  overscrollStep(state, 1, now + 10, true, true);
  assert.equal(state.after, 0);
  now += HINT_ANIM;
  const second = Array.from({ length: SWITCH_AFTER }, step);
  assert.deepEqual(second.map(result => result.go), [0, 0, 0, 0, 1]);
  assert.equal(HINT_AT, 5);
  assert.equal(SWITCH_AFTER, 5);
});

test("연속으로 들어온 작은 이벤트(트랙패드)는 한 번으로 센다", () => {
  const state = newOverscroll();
  for (let i = 0; i < 40; i++) overscrollStep(state, 1, i * 5, true, true, 8);
  assert.equal(state.count, 1);
});

test("마우스 휠은 빠르게 돌려도 한 칸마다 세고, 한 번에 여러 칸이 들어와도 칸 수만큼 센다", () => {
  const fast = newOverscroll();
  const results = [];
  for (let i = 0; i < HINT_AT; i++) results.push(overscrollStep(fast, 1, i * 20, true, true, 100));
  assert.equal(results[HINT_AT - 1].hint, 1);
  const coarse = newOverscroll();
  assert.equal(overscrollStep(coarse, 1, 0, true, true, 300).hint, 0);
  assert.equal(overscrollStep(coarse, 1, 50, true, true, 300).hint, 1);
});

test("끝이 아니거나 더 넘길 버전이 없거나 방향이 바뀌면 센 횟수를 지운다", () => {
  const state = newOverscroll();
  for (let i = 0; i < 4; i++) overscrollStep(state, 1, i * 200, true, true);
  assert.equal(state.count, 4);
  assert.deepEqual(overscrollStep(state, 1, 900, true, false), { hint: 0, go: 0 });
  assert.equal(state.count, 0);
  overscrollStep(state, 1, 1200, true, true);
  overscrollStep(state, -1, 1500, true, true);
  assert.equal(state.direction, -1);
  assert.equal(state.count, 1);
  assert.deepEqual(overscrollStep(state, -1, 2000, false, true), { hint: 0, go: 0 });
});

test("optional titles retain field styles and omit absent fields", () => {
  for (let mask = 1; mask < 8; mask++) {
    const entry = {};
    for (const [index, key] of ["tagline", "date", "version"].entries()) if (mask & (1 << index)) entry[key] = key;
    const html = changelogArticle(entry, 0);
    for (const key of ["tagline", "date", "version"]) assert.equal(html.includes(`class="cl-${key}"`), !!entry[key]);
  }
  assert.equal(changelogArticle({}, 0).includes("cl-head"), false);
});

test("items and titles are escaped without discarding long text", () => {
  const text = "아주긴문장".repeat(100) + "<script>";
  const html = changelogArticle({ tagline: "<b>Title</b>", versions: [{ items: [text] }] }, 0);
  assert.ok(html.includes("&lt;b&gt;Title&lt;/b&gt;"));
  assert.ok(html.includes("아주긴문장".repeat(100) + "&lt;script&gt;"));
});
