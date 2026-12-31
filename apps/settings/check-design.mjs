#!/usr/bin/env node
// Run with Node 20+ and Chrome. Only --lowchrome needs the optional linter.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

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
  console.log(`OK  ${tokens.size} design tokens, sample QR and ${files.length} app files`);
}

// Inject the probe in a disposable copy. A base URL keeps the real assets in use.
function checkPreview() {
  const chrome = process.env.CHROME || [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser",
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  ].find(existsSync);
  assert(chrome, "Set CHROME to the Chrome executable. --static checks sources only.");
  const dir = mkdtempSync(join(tmpdir(), "gokeys-design-"));
  try {
    const page = pathToFileURL(join(dir, "check.html"));
    const host = pathToFileURL(join(dir, "frame.html"));
    const probe = new URL("checks/design-probe.js", here);
    writeFileSync(page, html.replace("<head>", `<head><base href="${design}">`)
      .replace("</body>", `<script defer src="${probe}"></script></body>`));
    for (const [size, theme, reduced] of [
      [sizes[0], "dark", false], [sizes[1], "light", false], [sizes[0], "light", true],
    ]) {
      page.search = `?option=A&theme=${theme}&monitor=1&reduced=${+reduced}&size=${size}`;
      // Chrome counts its toolbar in --window-size. Size the page itself in CSS pixels.
      const [width, height] = size.split("x");
      writeFileSync(host, `<!doctype html><pre id="design-report"></pre>
        <script>window.onmessage = ({source, data}) => {
          if (source === frames[0] && data?.designReport)
            document.querySelector("pre").textContent = data.designReport;
        };</script>
        <iframe width="${width}" height="${height}" src="${page}"></iframe>`);
      const dom = execFileSync(chrome, [
        "--headless=new", "--no-first-run", "--disable-background-networking", "--disable-gpu",
        "--hide-scrollbars", `--user-data-dir=${dir}`, "--window-size=1280,900",
        ...(reduced ? ["--force-prefers-reduced-motion"] : []),
        "--virtual-time-budget=20000", "--dump-dom", host.href,
      ], { encoding: "utf8", timeout: 30000, stdio: ["ignore", "pipe", "pipe"] });
      const report = dom.match(/<pre id="design-report">([^<]+)<\/pre>/)?.[1];
      const job = `${size} ${theme}${reduced ? " reduced" : ""}`;
      assert.equal(report, "ok", `${job} · ${report || "missing design report"}`);
      console.log(`OK  ${job} · spacing, keyboard, motion, permissions and support`);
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
