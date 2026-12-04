// Self-test of scripts/deb-drop-appindicator.sh, the step of release.yml's
// Linux job that removes the unused libayatana-appindicator3-1 dependency
// from the bundler's .deb.
//
// Builds small packages laid out as Tauri's bundler writes them (gzip
// control and data members, `Depends: a, b, c` on one line) with
// dpkg-deb, runs the script with bash as the workflow does, and reads the
// result back with dpkg-deb and ar.
//
// Run: npm run test:deb-drop-appindicator (node --test). Needs bash, ar,
// tar, gzip and dpkg-deb; skipped where dpkg-deb is missing (Windows,
// macOS), as release.yml runs the script on Ubuntu only.

import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, describe, test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const script = join(here, "deb-drop-appindicator.sh");
const hasDpkg = process.platform !== "win32" && spawnSync("dpkg-deb", ["--version"]).status === 0;
const skip = hasDpkg ? false : "needs dpkg-deb; release.yml runs the script on Ubuntu only";
const work = mkdtempSync(join(tmpdir(), "sotyware-deb-drop-"));
after(() => rmSync(work, { recursive: true, force: true }));

const DEP = "libayatana-appindicator3-1";
let counter = 0;

/** A package like the bundler's, with the given Depends (null: no field). */
function deb(depends) {
  const root = join(work, `root-${++counter}`);
  mkdirSync(join(root, "DEBIAN"), { recursive: true });
  mkdirSync(join(root, "usr", "bin"), { recursive: true });
  writeFileSync(join(root, "usr", "bin", "sotyware"), "#!/bin/sh\necho stand-in binary\n");
  chmodSync(join(root, "usr", "bin", "sotyware"), 0o755);
  const fields = ["Package: sotyware", "Version: 1.4.0", "Architecture: amd64", "Maintainer: sotyware", "Priority: optional"];
  if (depends !== null) fields.push(`Depends: ${depends}`);
  fields.push("Description: stand-in", " (none)");
  writeFileSync(join(root, "DEBIAN", "control"), `${fields.join("\n")}\n`);
  const out = join(work, `sotyware-${counter}.deb`);
  const r = spawnSync("dpkg-deb", ["--root-owner-group", "-Zgzip", "--build", root, out], { encoding: "utf8" });
  assert.equal(r.status, 0, `dpkg-deb --build failed: ${r.stderr}`);
  return out;
}

function run(file) {
  return spawnSync("bash", [script, file], { encoding: "utf8" });
}

function field(file, name) {
  return spawnSync("dpkg-deb", ["-f", file, name], { encoding: "utf8" }).stdout.trim();
}

function member(file, name) {
  return spawnSync("ar", ["p", file, name], { maxBuffer: 1 << 26 }).stdout;
}

describe("deb-drop-appindicator.sh", { skip }, () => {
  test("the fixture is laid out like the bundler's package", () => {
    const file = deb(`${DEP}, libwebkit2gtk-4.1-0, libgtk-3-0`);
    const members = spawnSync("ar", ["t", file], { encoding: "utf8" }).stdout;
    assert.equal(members, "debian-binary\ncontrol.tar.gz\ndata.tar.gz\n");
  });

  test("removes the dependency and keeps the others in order", () => {
    const file = deb(`${DEP}, libwebkit2gtk-4.1-0, libgtk-3-0`);
    const before = readFileSync(file);
    const r = run(file);
    assert.equal(r.status, 0, r.stderr);
    assert.equal(field(file, "Depends"), "libwebkit2gtk-4.1-0, libgtk-3-0");
    assert.match(r.stdout, /Depends: libwebkit2gtk-4\.1-0, libgtk-3-0/);
    // Every other field stays.
    assert.equal(field(file, "Package"), "sotyware");
    assert.equal(field(file, "Version"), "1.4.0");
    assert.equal(field(file, "Description"), "stand-in\n (none)");
    // Member order, and the data member byte for byte.
    assert.equal(spawnSync("ar", ["t", file], { encoding: "utf8" }).stdout, "debian-binary\ncontrol.tar.gz\ndata.tar.gz\n");
    const original = join(work, "original.deb");
    writeFileSync(original, before);
    assert.ok(member(file, "data.tar.gz").equals(member(original, "data.tar.gz")), "data.tar.gz changed");
    // dpkg-deb still reads the whole package.
    const listed = spawnSync("dpkg-deb", ["-c", file], { encoding: "utf8" });
    assert.equal(listed.status, 0, listed.stderr);
    assert.match(listed.stdout, /\.\/usr\/bin\/sotyware/);
  });

  test("removes it wherever it is in the list", () => {
    const file = deb(`libwebkit2gtk-4.1-0, ${DEP}, libgtk-3-0`);
    assert.equal(run(file).status, 0);
    assert.equal(field(file, "Depends"), "libwebkit2gtk-4.1-0, libgtk-3-0");
  });

  test("drops the field when it was the only dependency", () => {
    const file = deb(DEP);
    const r = run(file);
    assert.equal(r.status, 0, r.stderr);
    assert.equal(field(file, "Depends"), "");
    assert.equal(spawnSync("dpkg-deb", ["-I", file]).status, 0);
  });

  test("leaves a look-alike package name alone", () => {
    const file = deb(`${DEP}-dev, libgtk-3-0`);
    const before = readFileSync(file);
    const r = run(file);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /Tauri no longer adds it, remove this step/);
    assert.ok(readFileSync(file).equals(before), "the package was changed");
  });

  test("refuses, changing nothing, a package without the dependency", () => {
    for (const depends of ["libwebkit2gtk-4.1-0, libgtk-3-0", null]) {
      const file = deb(depends);
      const before = readFileSync(file);
      const r = run(file);
      assert.equal(r.status, 1);
      assert.match(r.stderr, /does not depend on libayatana-appindicator3-1/);
      assert.ok(readFileSync(file).equals(before), "the package was changed");
    }
  });

  test("refuses a package with other members", () => {
    const root = join(work, "xz-root");
    mkdirSync(join(root, "DEBIAN"), { recursive: true });
    writeFileSync(join(root, "DEBIAN", "control"), `Package: sotyware\nVersion: 1.4.0\nArchitecture: amd64\nMaintainer: sotyware\nDepends: ${DEP}\nDescription: stand-in\n`);
    const file = join(work, "xz.deb");
    assert.equal(spawnSync("dpkg-deb", ["--root-owner-group", "-Zxz", "--build", root, file]).status, 0);
    const copy = join(work, "xz-copy.deb");
    copyFileSync(file, copy);
    const r = run(copy);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /unexpected members/);
    assert.ok(readFileSync(copy).equals(readFileSync(file)), "the package was changed");
  });

  test("needs exactly one argument", () => {
    assert.equal(spawnSync("bash", [script], { encoding: "utf8" }).status, 2);
  });
});
