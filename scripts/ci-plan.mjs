#!/usr/bin/env node
// Which test jobs of ci.yml and macos.yml still have to run (ADR-081).
//
// A job is left out only when GitHub's own records show that it passed on
// the same inputs: the newest finished result of that job, on a commit whose
// files the job depends on are identical, is a success at most MAX_AGE_DAYS
// old. Runs of pull requests never count. With `--exact` (release.yml) only
// results on this very commit count. Anything unknown, an API error
// included, means the job runs.
//
//   node scripts/ci-plan.mjs <ci|macos> [--exact] [--full]
//
// Reads GITHUB_REPOSITORY, GITHUB_RUN_ID, GITHUB_API_URL and GH_TOKEN (needs
// `actions: read`), and the history of the checkout (fetch-depth: 50). Writes
// the jobs to run to GITHUB_OUTPUT: `<group>=<JSON matrix>`, `[]` for none.
// Only Node built-ins.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** New versions of Rust, the runner images and the crates' advisories reach
 * the tests at least this often on an active branch. */
export const MAX_AGE_DAYS = 7;
const HISTORY = 50;

/** Everything in the repository counts for the desktop jobs except what no
 * step of them reads, so a new file or folder is tested until listed here. */
function desktopInput(path, workflow) {
  if (path.startsWith(".github/")) return path === `.github/workflows/${workflow}.yml`;
  if (path.endsWith(".md")) return false; // as in the workflows' paths-ignore
  return !["docs/", "design/", ".claude/", "server/nas/", "server/ops/"].some((d) => path.startsWith(d));
}

/** The account service: its folder and the two files it compiles in. */
function serverInput(path) {
  return (
    (path.startsWith("server/") && !path.endsWith(".md")) ||
    ["package.json", "src-tauri/update-key.pub", "scripts/ci-plan.mjs", ".github/workflows/ci.yml"].includes(path)
  );
}

/** Per workflow: `name` is the job's name on GitHub, `matrix` what it runs with. */
export const JOBS = {
  ci: [
    { group: "headless", name: "headless (ubuntu-22.04)", matrix: { os: "ubuntu-22.04" }, input: (p) => desktopInput(p, "ci") },
    { group: "headless", name: "headless (windows-latest)", matrix: { os: "windows-latest" }, input: (p) => desktopInput(p, "ci") },
    { group: "server", name: "account service (ubuntu-22.04)", matrix: { os: "ubuntu-22.04" }, input: serverInput },
  ],
  macos: [
    {
      group: "test",
      name: "macOS tests (aarch64)",
      matrix: { arch: "aarch64", runner: "macos-15", machine: "arm64" },
      input: (p) => desktopInput(p, "macos"),
    },
    {
      group: "test",
      name: "macOS tests (x86_64)",
      matrix: { arch: "x86_64", runner: "macos-15-intel", machine: "x86_64" },
      input: (p) => desktopInput(p, "macos"),
    },
  ],
};

/**
 * The hash of a job's inputs in a commit, from `git ls-tree -r -z` (mode,
 * type, blob and path of every file).
 * @param {string} tree
 * @param {(path: string) => boolean} input
 */
export function fingerprint(tree, input) {
  const hash = createHash("sha256");
  for (const entry of tree.split("\0")) {
    if (entry !== "" && input(entry.slice(entry.indexOf("\t") + 1))) hash.update(entry + "\0");
  }
  return hash.digest("hex");
}

/** Whether a run's results may be reused: this repository's own, never a pull request's. */
export function trusted(run, repository, currentRun) {
  return (
    ["push", "workflow_dispatch"].includes(run.event) &&
    run.head_repository?.full_name === repository &&
    String(run.id) !== String(currentRun)
  );
}

/**
 * The pass that lets a job be skipped, or null. Its newest finished result
 * decides, so a failure after a pass makes it run again; cancelled and
 * skipped jobs say nothing.
 * @param {string} name
 * @param {{name: string, conclusion: string | null, completed_at: string | null}[]} results
 * @param {number} now
 */
export function passed(name, results, now) {
  const newest = results
    // Called from release.yml, a job is named "ci / headless (…)".
    .filter((j) => j.name === name || j.name.endsWith(` / ${name}`))
    .filter((j) => ["success", "failure", "timed_out"].includes(j.conclusion ?? "") && j.completed_at)
    .sort((a, b) => Date.parse(b.completed_at) - Date.parse(a.completed_at))[0];
  if (newest === undefined || newest.conclusion !== "success") return null;
  return now - Date.parse(newest.completed_at) <= MAX_AGE_DAYS * 86_400_000 ? newest : null;
}

function git(...args) {
  return execFileSync("git", args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
}

async function api(path) {
  const { GITHUB_API_URL = "https://api.github.com", GITHUB_REPOSITORY, GH_TOKEN } = process.env;
  const headers = { Accept: "application/vnd.github+json", "User-Agent": "ci-plan" };
  if (GH_TOKEN) headers["Authorization"] = `Bearer ${GH_TOKEN}`;
  const answer = await fetch(`${GITHUB_API_URL}/repos/${GITHUB_REPOSITORY}/actions/${path}`, {
    headers,
    signal: AbortSignal.timeout(20_000),
  });
  if (!answer.ok) throw new Error(`${path}: HTTP ${answer.status}`);
  return answer.json();
}

/** The jobs of `workflow` that passed already: name → the job's record. */
async function reusable(workflow, exact) {
  const commits = git("rev-list", `--max-count=${exact ? 1 : HISTORY}`, "HEAD").trim().split("\n");
  const trees = new Map(commits.map((c) => [c, git("ls-tree", "-r", "-z", c)]));
  const same = new Map(
    JOBS[workflow].map((job) => {
      const want = fingerprint(trees.get(commits[0]), job.input);
      return [job.name, new Set(commits.filter((c) => fingerprint(trees.get(c), job.input) === want))];
    }),
  );
  const filter = exact ? `&head_sha=${commits[0]}` : "";
  const lists = await Promise.all(
    [`${workflow}.yml`, "release.yml"].map((w) => api(`workflows/${w}/runs?per_page=${HISTORY}${filter}`)),
  );
  const runs = lists
    .flatMap((l) => l.workflow_runs)
    .filter((r) => trusted(r, process.env.GITHUB_REPOSITORY, process.env.GITHUB_RUN_ID))
    .filter((r) => [...same.values()].some((s) => s.has(r.head_sha)));
  const results = await Promise.all(
    runs.map(async (r) => (await api(`runs/${r.id}/jobs?filter=all&per_page=100`)).jobs.map((j) => ({ ...j, sha: r.head_sha }))),
  );
  const found = new Map();
  for (const job of JOBS[workflow]) {
    const pass = passed(job.name, results.flat().filter((j) => same.get(job.name).has(j.sha)), Date.now());
    if (pass !== null) found.set(job.name, pass);
  }
  return found;
}

async function main(args) {
  const workflow = args[0];
  if (!Object.hasOwn(JOBS, workflow) || args.slice(1).some((a) => a !== "--exact" && a !== "--full")) {
    console.error("usage: ci-plan.mjs <ci|macos> [--exact] [--full]");
    process.exit(2);
  }
  let found = new Map();
  if (!args.includes("--full")) {
    try {
      found = await reusable(workflow, args.includes("--exact"));
    } catch (e) {
      console.log(`::warning::earlier results could not be read, so every job runs: ${e.message}`);
    }
  }
  const groups = {};
  const lines = [];
  for (const job of JOBS[workflow]) {
    groups[job.group] ??= [];
    const pass = found.get(job.name);
    if (pass === undefined) groups[job.group].push(job.matrix);
    lines.push(`- ${job.name}: ${pass ? `not run, [passed](${pass.html_url}) on ${pass.sha.slice(0, 7)}, ${pass.completed_at}` : "runs"}`);
  }
  console.log(lines.join("\n"));
  const { GITHUB_OUTPUT, GITHUB_STEP_SUMMARY } = process.env;
  for (const [group, matrix] of Object.entries(groups)) {
    if (GITHUB_OUTPUT) appendFileSync(GITHUB_OUTPUT, `${group}=${JSON.stringify(matrix)}\n`);
  }
  if (GITHUB_STEP_SUMMARY) appendFileSync(GITHUB_STEP_SUMMARY, `${lines.join("\n")}\n`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main(process.argv.slice(2));
