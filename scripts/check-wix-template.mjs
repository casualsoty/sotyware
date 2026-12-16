#!/usr/bin/env node
// Guards sotyware's MSI template (ADR-073), src-tauri/windows/main.wxs: a
// copy of Tauri's own template changed so that an update does not bring
// back a desktop shortcut the user deleted.
//
//   node scripts/check-wix-template.mjs              the template and its pin
//   node scripts/check-wix-template.mjs --msi <x.msi>   also a built MSI
//
// Without arguments (in test:headless): tauri.conf.json uses the template,
// the template still carries sotyware's change, and the @tauri-apps/cli
// installed is the one the copy was taken for. A newer CLI may bring a newer
// bundler template: compare it with the copy, carry the change over, then
// update the version in the template's header.
//
// With --msi (release-build.yml, on the MSI just built): the desktop
// shortcut's component has the condition, and the search that feeds it
// looks for the shortcut on the desktop. Reads the file only.

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cfbStreams, msiTables } from "./check-installer-icons.mjs";

const PREFIX = "wix-template: ";
const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..");

export const TEMPLATE_PATH = "windows/main.wxs";
export const CONDITION = "NOT WIX_UPGRADE_DETECTED OR SOTYWARE_DESKTOP_SHORTCUT";
export const PROPERTY = "SOTYWARE_DESKTOP_SHORTCUT";
const COMPONENT = "ApplicationShortcutDesktop";
const SHORTCUT = "ApplicationDesktopShortcut";

/**
 * What is wrong with the template, its use in tauri.conf.json and its pin.
 * @param {{ template: string, conf: any, cliVersion: string }} input
 * @returns {string[]}
 */
export function templateProblems({ template, conf, cliVersion }) {
  const problems = [];
  if (conf?.bundle?.windows?.wix?.template !== TEMPLATE_PATH) {
    problems.push(`tauri.conf.json: bundle.windows.wix.template must be "${TEMPLATE_PATH}"`);
  }
  const pin = /the bundler of @tauri-apps\/cli (\S+?),/.exec(template);
  if (!pin) {
    problems.push("the template's header names no @tauri-apps/cli version");
  } else if (pin[1] !== cliVersion) {
    problems.push(
      `the template was copied for @tauri-apps/cli ${pin[1]}, but ${cliVersion} is installed: compare it with the new bundler's main.wxs, carry sotyware's change over and update the header`,
    );
  }
  if (!template.includes(`<Condition>${CONDITION}</Condition>`)) {
    problems.push("the desktop shortcut's component lost its condition");
  }
  if (!new RegExp(`<Property Id="${PROPERTY}" Secure="yes">\\s*<DirectorySearch [^>]*Path="\\[DesktopFolder\\]"`).test(template)) {
    problems.push(`the search for the desktop shortcut (${PROPERTY}) is missing`);
  }
  return problems;
}

/**
 * What is wrong with the desktop shortcut in an MSI's tables.
 * @param {Record<string, Record<string, unknown>[]>} t Component, Shortcut, AppSearch, Signature, DrLocator
 * @returns {string[]}
 */
export function shortcutTableProblems(t) {
  const problems = [];
  const shortcut = t.Shortcut.find((r) => r.Shortcut === SHORTCUT);
  if (!shortcut) problems.push(`no shortcut ${SHORTCUT}`);
  else if (shortcut.Component_ !== COMPONENT) problems.push(`${SHORTCUT} belongs to ${shortcut.Component_}, not ${COMPONENT}`);
  const component = t.Component.find((r) => r.Component === COMPONENT);
  if (!component) problems.push(`no component ${COMPONENT}`);
  else if (component.Condition !== CONDITION) problems.push(`${COMPONENT}'s condition is ${JSON.stringify(component.Condition)}, not "${CONDITION}"`);
  const search = t.AppSearch.find((r) => r.Property === PROPERTY);
  if (!search) {
    problems.push(`no AppSearch row sets ${PROPERTY}`);
  } else {
    const sig = t.Signature.find((r) => r.Signature === search.Signature_);
    const file = String(sig?.FileName ?? "").split("|").pop();
    if (file !== "sotyware.lnk") problems.push(`${PROPERTY} looks for ${JSON.stringify(file)}, not "sotyware.lnk"`);
    if (!t.DrLocator.some((r) => String(r.Path ?? "") === "[DesktopFolder]")) problems.push("no directory search in [DesktopFolder]");
  }
  return problems;
}

/** @param {Buffer} msi */
export function msiProblems(msi) {
  return shortcutTableProblems(msiTables(cfbStreams(msi), ["Component", "Shortcut", "AppSearch", "Signature", "DrLocator"]));
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const msis = [];
  for (let i = 0; i < args.length; i += 2) {
    if (args[i] !== "--msi" || args[i + 1] === undefined) {
      console.error(`${PREFIX}usage: node scripts/check-wix-template.mjs [--msi <file.msi>]...`);
      process.exit(2);
    }
    msis.push(args[i + 1]);
  }
  const problems = templateProblems({
    template: readFileSync(join(repo, "src-tauri", TEMPLATE_PATH), "utf8"),
    conf: JSON.parse(readFileSync(join(repo, "src-tauri", "tauri.conf.json"), "utf8")),
    cliVersion: JSON.parse(readFileSync(join(repo, "node_modules", "@tauri-apps", "cli", "package.json"), "utf8")).version,
  });
  for (const path of msis) {
    try {
      problems.push(...msiProblems(readFileSync(path)).map((p) => `${path}: ${p}`));
    } catch (e) {
      problems.push(`${path}: ${e.message}`);
    }
  }
  for (const p of problems) console.error(`${PREFIX}FAIL ${p}`);
  if (problems.length) process.exit(1);
  console.log(`${PREFIX}ok: the MSI template keeps a deleted desktop shortcut deleted on updates${msis.length ? `; checked ${msis.join(", ")}` : ""}`);
}
