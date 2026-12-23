// Tests of scripts/ci-plan.mjs (ADR-081): what counts as a job's input, and
// which earlier results let it be skipped.
//
// Run: npm run test:ci-plan (node --test).

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";

import { JOBS, MAX_AGE_DAYS, fingerprint, gate, newestResult, passed, selected, trusted } from "./ci-plan.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const job = (name) => Object.values(JOBS).flat().find((j) => j.name === name);
const mac = job("macOS tests (aarch64)");
const linux = job("headless (ubuntu-22.04)");
const server = job("account service (ubuntu-22.04)");

const tree = (files) => Object.entries(files).map(([p, blob]) => `100644 blob ${blob}\t${p}\0`).join("");
const BASE = { "src/App.svelte": "a", "server/src/api.rs": "b", "docs/x.md": "c", "package.json": "d" };
const changes = (j, files) => fingerprint(tree(BASE), j.input) !== fingerprint(tree({ ...BASE, ...files }), j.input);

test("a change to anything a job reads changes its fingerprint", () => {
  for (const path of ["src/App.svelte", "src-tauri/Cargo.lock", "server/src/api.rs", "scripts/new.sh", "tests/desktop/run.sh", "a-new-folder/file"]) {
    assert.ok(changes(mac, { [path]: "z" }), path);
    assert.ok(changes(linux, { [path]: "z" }), path);
  }
  assert.ok(changes(mac, { ".github/workflows/macos.yml": "z" }));
  assert.ok(changes(linux, { ".github/workflows/ci.yml": "z" }));
  for (const path of ["server/src/api.rs", "server/nas/build.sh", "server/ops/sotyware-deploy", "package.json", "src-tauri/update-key.pub", ".github/workflows/ci.yml"]) {
    assert.ok(changes(server, { [path]: "z" }), path);
  }
});

test("a removed file changes the fingerprint", () => {
  const { "src/App.svelte": _, ...rest } = BASE;
  assert.notEqual(fingerprint(tree(BASE), mac.input), fingerprint(tree(rest), mac.input));
});

test("what a job does not read leaves it alone", () => {
  for (const path of ["docs/x.md", "README.md", "design/coin-3d/build_coin.py", "server/nas/build.sh", ".github/workflows/release.yml"]) {
    assert.ok(!changes(mac, { [path]: "z" }), path);
    assert.ok(!changes(linux, { [path]: "z" }), path);
  }
  assert.ok(!changes(mac, { ".github/workflows/ci.yml": "z" }));
  assert.ok(!changes(server, { "src/App.svelte": "z", "src-tauri/src/lib.rs": "z" }));
});

const NOW = Date.parse("2026-12-23T12:00:00Z");
const result = (conclusion, completed_at, name = mac.name) => ({ name, conclusion, completed_at });

test("the newest finished result decides", () => {
  const pass = result("success", "2026-12-23T10:00:00Z");
  assert.equal(passed(mac.name, [pass], NOW), pass);
  assert.equal(passed(mac.name, [pass, result("failure", "2026-12-23T11:00:00Z")], NOW), null);
  assert.equal(passed(mac.name, [pass, result("timed_out", "2026-12-23T11:00:00Z")], NOW), null);
  assert.equal(passed(mac.name, [pass, result("failure", "2026-12-23T09:00:00Z")], NOW), pass);
});

test("cancelled, skipped and unfinished jobs, and other jobs, prove nothing", () => {
  const other = result("success", "2026-12-23T10:00:00Z", "macOS tests (x86_64)");
  const none = [result("cancelled", "2026-12-23T10:00:00Z"), result("skipped", "2026-12-23T10:00:00Z"), result(null, null), other];
  assert.equal(passed(mac.name, none, NOW), null);
});

test("a result from a called workflow counts, an old one does not", () => {
  const called = result("success", "2026-12-23T10:00:00Z", `macos / ${mac.name}`);
  assert.equal(passed(mac.name, [called], NOW), called);
  const old = new Date(NOW - (MAX_AGE_DAYS * 86_400_000 + 1000)).toISOString();
  assert.equal(passed(mac.name, [result("success", old)], NOW), null);
});

test("only this repository's own runs count, never a pull request's or this run's", () => {
  const run = (event, full_name = "o/r", id = 1) => ({ id, event, head_repository: { full_name } });
  assert.ok(trusted(run("push"), "o/r", "2"));
  assert.ok(trusted(run("workflow_dispatch"), "o/r", "2"));
  assert.ok(trusted(run("schedule"), "o/r", "2"));
  assert.ok(!trusted(run("pull_request"), "o/r", "2"));
  assert.ok(!trusted(run("push", "fork/r"), "o/r", "2"));
  assert.ok(!trusted(run("push"), "o/r", "1"));
  assert.ok(!trusted({ id: 1, event: "push", head_repository: null }, "o/r", "2"));
});

test("Apple Silicon is tested at night or when everything is asked for, Intel otherwise", () => {
  const names = (w, which) => selected(w, which).map((j) => j.name);
  assert.deepEqual(names("macos", "daily"), ["macOS tests (x86_64)"]);
  assert.deepEqual(names("macos", "nightly"), [mac.name]);
  assert.deepEqual(names("macos", "all"), [mac.name, "macOS tests (x86_64)"]);
  assert.equal(names("ci", "daily").length, JOBS.ci.length);
});

test("a release is stopped by a failure, never by a missing result", () => {
  const at = (days) => new Date(NOW - days * 86_400_000).toISOString();
  const verdict = (...results) => gate(newestResult(mac.name, results), NOW);
  assert.equal(verdict(result("success", at(1))), "ok");
  assert.equal(verdict(result("failure", at(1))), "blocked");
  assert.equal(verdict(result("timed_out", at(1))), "blocked");
  assert.equal(verdict(result("failure", at(20))), "blocked");
  assert.equal(verdict(result("failure", at(2)), result("success", at(1))), "ok");
  assert.equal(verdict(result("success", at(2)), result("failure", at(1))), "blocked");
  assert.equal(verdict(result("success", at(MAX_AGE_DAYS + 1))), "unknown");
  assert.equal(verdict(), "unknown");
  assert.equal(verdict(result("cancelled", at(0)), result("success", at(3))), "ok");
  assert.equal(verdict(result("cancelled", at(0))), "unknown");
});

test("the names match the workflows' own, or nothing would ever be found", () => {
  const text = (w) => readFileSync(join(root, ".github/workflows", `${w}.yml`), "utf8");
  assert.match(text("ci"), /name: headless \(\$\{\{ matrix\.os \}\}\)/);
  assert.match(text("ci"), /name: account service \(\$\{\{ matrix\.os \}\}\)/);
  assert.match(text("macos"), /name: macOS tests \(\$\{\{ matrix\.arch \}\}\)/);
});
