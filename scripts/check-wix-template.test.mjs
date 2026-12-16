// Tests for scripts/check-wix-template.mjs: `npm run test:wix-template-guard`.
// The real MSI is checked by release-build.yml.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { CONDITION, PROPERTY, shortcutTableProblems, templateProblems } from "./check-wix-template.mjs";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const template = readFileSync(join(repo, "src-tauri", "windows", "main.wxs"), "utf8");
const conf = JSON.parse(readFileSync(join(repo, "src-tauri", "tauri.conf.json"), "utf8"));
const pinned = /the bundler of @tauri-apps\/cli (\S+?),/.exec(template)[1];

test("the repository's template passes", () => {
  assert.deepEqual(templateProblems({ template, conf, cliVersion: pinned }), []);
});

test("a different CLI, a lost change or an unused template fail", () => {
  assert.match(templateProblems({ template, conf, cliVersion: "2.99.0" }).join(), /copied for @tauri-apps\/cli/);
  const noCondition = template.replace(`<Condition>${CONDITION}</Condition>`, "");
  assert.match(templateProblems({ template: noCondition, conf, cliVersion: pinned }).join(), /lost its condition/);
  const noSearch = template.replace(`<Property Id="${PROPERTY}"`, `<Property Id="OTHER"`);
  assert.match(templateProblems({ template: noSearch, conf, cliVersion: pinned }).join(), /search for the desktop shortcut/);
  assert.match(templateProblems({ template, conf: { bundle: {} }, cliVersion: pinned }).join(), /bundle.windows.wix.template/);
});

const tables = () => ({
  Shortcut: [{ Shortcut: "ApplicationDesktopShortcut", Component_: "ApplicationShortcutDesktop" }],
  Component: [{ Component: "ApplicationShortcutDesktop", Condition: CONDITION }],
  AppSearch: [{ Property: PROPERTY, Signature_: "SotywareDesktopShortcutFile" }],
  Signature: [{ Signature: "SotywareDesktopShortcutFile", FileName: "sotyware.lnk" }],
  DrLocator: [{ Signature_: "SotywareDesktopShortcutFile", Parent: null, Path: "[DesktopFolder]", Depth: 0 }],
});

test("an MSI with the condition and the search passes", () => {
  assert.deepEqual(shortcutTableProblems(tables()), []);
});

test("Tauri's own MSI (no condition, no search) fails", () => {
  const t = tables();
  t.Component[0].Condition = null;
  t.AppSearch = [];
  const problems = shortcutTableProblems(t);
  assert.equal(problems.length, 2, problems.join("\n"));
  assert.match(problems[0], /condition is null/);
  assert.match(problems[1], /no AppSearch row/);
});

test("a search for another file or folder fails", () => {
  const t = tables();
  t.Signature[0].FileName = "other.lnk";
  t.DrLocator[0].Path = "[ProgramMenuFolder]";
  const problems = shortcutTableProblems(t);
  assert.equal(problems.length, 2, problems.join("\n"));
});
