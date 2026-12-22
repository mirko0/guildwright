// Runs all test files at the same time; each has its own service and fake Discord.
// Usage: node tests/run.mjs path/to/guildwright[.exe] [name of one file]
import fs from "node:fs";
import { spawn } from "node:child_process";

const [binary, only = ""] = process.argv.slice(2), here = new URL(".", import.meta.url);
const files = fs.readdirSync(here).filter((f) => f.endsWith(".test.mjs") && f.includes(only));
const results = await Promise.all(files.map((file) => new Promise((done) => {
  const child = spawn(process.execPath, [new URL(file, here).pathname.replace(/^\/(\w:)/, "$1"), binary]);
  let out = "";
  for (const s of [child.stdout, child.stderr]) s.on("data", (d) => (out += d));
  child.on("exit", (code) => { console.log(out); done({ file, ok: code === 0, checks: (out.match(/^  ok  /gm) || []).length }); });
})));
console.log(results.map((r) => `${r.ok ? "passed" : "FAILED"}  ${r.file}  ${r.checks} checks`).join("\n"));
console.log(`${results.reduce((n, r) => n + r.checks, 0)} checks`);
process.exitCode = results.every((r) => r.ok) ? 0 : 1;
