#!/usr/bin/env node
// Run with Node 20+ on macOS (--static: anywhere). Only --lowchrome needs the optional linter.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const here = new URL("./", import.meta.url);
const design = new URL("../../docs/gokeys/ui/guided-setup/", here);
const read = (name) => readFileSync(new URL(name, design), "utf8");
const html = read("preview.html");
const css = read("tokens.css");
const js = read("preview.js");
const styles = read("preview.css");
const sizes = ["760x560", "980x720", "1280x800", "1440x900"];
const themes = ["light", "dark"];

function checkSources() {
  const tokens = new Set(Array.from(css.matchAll(/(--gk-[\w-]+)\s*:/g), (m) => m[1]));
  const uses = new Set((styles + js + read("illustrations.js")).match(/--gk-[\w-]+/g));
  for (const key of uses) assert(tokens.has(key), `Undeclared design token ${key}`);
  for (const key of tokens) assert(uses.has(key) || css.includes(`var(${key})`), `Unused design token ${key}`);

  // These invariants apply to today's Tauri UI as well as the design reference.
  const ui = new URL("ui/", here);
  const files = readdirSync(ui, { recursive: true }).filter((f) => /\.(html|js)$/.test(f) && !f.endsWith(".test.js"));
  const nativePicker = /<(?:select|datalist)\b|createElement\(\s*["'`](?:select|datalist)["'`]|\.showPicker\s*\(/i;
  for (const file of files) {
    const source = readFileSync(new URL(file, ui), "utf8");
    assert.doesNotMatch(source, nativePicker, `ui/${file} must use the shared Menu control`);
    assert.doesNotMatch(source, /sample-vietqr\.png|docs\/gokeys\/ui\/|id="typing-engine"/, `Preview leaked into ui/${file}`);
  }
  assert.doesNotMatch(html + js, nativePicker, "Native dropdown in the reference");
  assert.match(html, /href="tokens\.css"/, "Load the shared design tokens");
  // This exact PNG decodes to a plain demo message. It contains no payment details.
  const sample = readFileSync(new URL("sample-vietqr.png", design));
  assert.equal(createHash("sha256").update(sample).digest("hex"),
    "bd4a21fdc430f3a7065b7d8d303d445539f7825b50876667efef59b74f66c23d",
    "Restore the approved non-payable sample QR");
  // The real code: MB Bank 995993979, no amount. Money goes where this file says,
  // so it changes only together with this hash, after a scan with a banking app.
  assert.equal(createHash("sha256").update(readFileSync(new URL("ui/vietqr.svg", here))).digest("hex"),
    "dc02b9a67cf01ea85331ebcbe9a40893456b55589af0add5d632d3df8c7d97b7",
    "ui/vietqr.svg is not the checked payment code");
  console.log(`OK  ${tokens.size} design tokens, sample QR and ${files.length} app files`);
}

// Inject the probe in a disposable copy, drawn by WebKit like the other page
// checks. The copy sits beside links to the repository, so the real assets load.
function checkPreview() {
  const dir = mkdtempSync(join(tmpdir(), "gokeys-design-"));
  try {
    const root = join(dir, "root");
    mkdirSync(root);
    for (const name of ["docs", "apps"]) symlinkSync(fileURLToPath(new URL(`../../${name}`, here)), join(root, name));
    writeFileSync(join(root, "check.html"), html
      .replace("<head>", `<head><base href="/docs/gokeys/ui/guided-setup/">
        <script>addEventListener("message", ({ data }) => {
          if (data?.designReport) document.body.insertAdjacentHTML("beforeend", "<pre id=design-report hidden></pre>"),
            document.getElementById("design-report").textContent = data.designReport;
        });</script>`)
      .replace("</body>", `<script defer src="/apps/settings/checks/design-probe.js"></script></body>`));
    const jobs = [[sizes[0], "dark", false], [sizes[1], "light", false], [sizes[0], "light", true]]
      .map(([size, theme, reduced]) => ({ size, theme, reduced, name: `${size}-${theme}${reduced ? "-reduced" : ""}` }));
    writeFileSync(join(dir, "jobs.tsv"), jobs.map(({ size, theme, reduced, name }) => [
      name, `check.html?option=A&theme=${theme}&monitor=1&reduced=${+reduced}&size=${size}`,
      ...size.split("x"), reduced ? "reduce" : "",
    ].join("\t")).join("\n") + "\n");
    execFileSync("bash", ["-c", '. "$1/checks/webkit.sh"; webkit_run "$2" "$2/root" "$2/jobs.tsv" design-report 3',
      "check-design", fileURLToPath(here), dir], { stdio: "inherit" });
    for (const { name } of jobs) {
      const report = readFileSync(join(dir, "reports", `${name}.json`), "utf8");
      assert.equal(report, "ok", `${name} · ${report || "missing design report"}`);
      console.log(`OK  ${name} · spacing, keyboard, motion, permissions and support`);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function lint() {
  const scenes = ["method", "prefs", "access", "mac", "listed", "enabled", "partial", "monitor",
    "monitor-on", "missing", "denied-panel", "ready", "support", "donation", "settings", "panel"];
  for (const theme of themes) {
    const page = new URL("preview.html", design);
    const urls = [`${page}?theme=${theme}`, ...scenes.map((s) => `${page}?option=A&screen=${s}&theme=${theme}`)];
    console.log(`Lowchrome · ${theme} · ${urls.length} views at ${sizes.join(", ")}`);
    execFileSync(process.env.LOWCHROME || "npx", [
      ...(process.env.LOWCHROME ? [] : ["--yes", "lowchrome@0.3.0"]),
      fileURLToPath(design), ...urls.flatMap((u) => ["--url", u]),
      ...sizes.flatMap((s) => ["--viewport", s]),
    ], { stdio: "inherit" });
  }
}

const [command, ...extra] = process.argv.slice(2);
assert(!extra.length && [undefined, "--static", "--lowchrome"].includes(command),
  "Usage: node apps/settings/check-design.mjs [--static | --lowchrome]");
checkSources();
if (command !== "--static") checkPreview();
if (command === "--lowchrome") lint();
