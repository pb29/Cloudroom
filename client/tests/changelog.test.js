import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseYamlLite, launchChangelogEntries, changelogWindow, changelogArticle } from "../src/changelog.js";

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

test("release windows contain only the reading release and three neighbours on each side", () => {
  assert.deepEqual(changelogWindow(0, 20), { start: 0, end: 4 });
  assert.deepEqual(changelogWindow(8, 20), { start: 5, end: 12 });
  assert.deepEqual(changelogWindow(19, 20), { start: 16, end: 20 });
  assert.deepEqual(changelogWindow(1, 3), { start: 0, end: 3 });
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
