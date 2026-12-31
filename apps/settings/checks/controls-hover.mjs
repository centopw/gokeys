#!/usr/bin/env node
// The one state a page's own script cannot make: a real pointer resting on one
// row while the keyboard is on another. Chrome's DevTools protocol dispatches a
// true mouse move, so :hover is real, and focus is set through the page.
//
// The guide's rule: a parked pointer must never override keyboard navigation, so
// one row answers — never two. This checks the keycaps (--react) and the two
// reactions (opacity), in both directions: with the keyboard elsewhere hover is
// dead, and with no focus the pointer answers again.
//
// Usage: node controls-hover.mjs http://127.0.0.1:PORT/controls-demo.html?t=light
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const url = process.argv[2];
if (!url) {
  console.error("usage: controls-hover.mjs URL");
  process.exit(2);
}

const profile = mkdtempSync(join(tmpdir(), "gokeys-hover-"));
const chrome = spawn(
  CHROME,
  [
    "--headless=new",
    "--no-first-run",
    "--disable-gpu",
    "--hide-scrollbars",
    "--window-size=980,720",
    `--user-data-dir=${profile}`,
    "--remote-debugging-port=0",
    "--remote-allow-origins=*",
    url,
  ],
  { stdio: "ignore" },
);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function devtoolsPort() {
  const file = join(profile, "DevToolsActivePort");
  for (let tick = 0; tick < 200; tick += 1) {
    if (existsSync(file)) {
      const [port, path] = readFileSync(file, "utf8").split("\n");
      if (port && path) return { port, path };
    }
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 50);
  }
  throw new Error("Chrome never wrote DevToolsActivePort");
}

async function pageTarget(port) {
  for (let tick = 0; tick < 100; tick += 1) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      const page = list.find((target) => target.type === "page" && target.webSocketDebuggerUrl);
      if (page) return page.webSocketDebuggerUrl;
    } catch {
      // Chrome is not listening yet.
    }
    await sleep(50);
  }
  throw new Error("Chrome never listed a page target");
}

async function connect(wsUrl) {
  const socket = new WebSocket(wsUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve, { once: true });
    socket.addEventListener("error", () => reject(new Error("CDP socket failed")), { once: true });
  });
  let next = 0;
  const waiting = new Map();
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    const settle = waiting.get(message.id);
    if (!settle) return;
    waiting.delete(message.id);
    if (message.error) settle.reject(new Error(message.error.message));
    else settle.resolve(message.result);
  });
  const send = (method, params = {}) => {
    const id = (next += 1);
    socket.send(JSON.stringify({ id, method, params }));
    return new Promise((resolve, reject) => waiting.set(id, { resolve, reject }));
  };
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.text || "page threw");
    return result.value;
  };
  return { socket, send, evaluate };
}

const READ = `(() => {
  const cap = (selector) => {
    const node = document.querySelector(selector);
    return node ? getComputedStyle(node).getPropertyValue("--react").trim() || "none" : "missing";
  };
  const opacity = (selector) => {
    const node = document.querySelector(selector);
    return node ? Number(getComputedStyle(node).opacity) : -1;
  };
  const row = (kind) => document.querySelector('.supportLink[data-kind="' + kind + '"]');
  const box = (kind) => {
    const r = row(kind).getBoundingClientRect();
    return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
  };
  return {
    star: cap('.cap[data-cap="star"]'),
    bubble: cap('.cap[data-cap="bubble"]'),
    cup: cap(".keymain"),
    shine: opacity(".setup-art .shine"),
    dots: opacity(".setup-art .typingDots"),
    focused: document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.kind || "" : "",
    rows: document.querySelectorAll("#support-page .supportLink").length,
    box: { star: box("star"), bubble: box("bubble") },
  };
})()`;

const faults = [];
const expect = (state, name, want, why) => {
  if (state[name] !== want) faults.push(`${why} (saw ${JSON.stringify(state[name])}, want ${JSON.stringify(want)})`);
};

let client;
let code = 1;
try {
  const { port } = devtoolsPort();
  client = await connect(await pageTarget(port));
  const { send, evaluate } = client;

  let state = null;
  for (let tick = 0; tick < 200; tick += 1) {
    state = await evaluate("document.readyState === 'complete' && " + READ).catch(() => null);
    if (state && state.rows >= 2) break;
    await sleep(50);
  }
  if (!state || state.rows < 2) throw new Error("the support page never mounted");
  await evaluate("document.activeElement && document.activeElement.blur()");
  // The rows sit below the fold in this demo; both must be on screen, or the
  // pointer would be over nothing and every answer below would be a false green.
  await evaluate(`document.querySelector('.supportLink[data-kind="bubble"]').scrollIntoView({ block: "center" })`);
  await sleep(120);

  // Puts the real pointer on a row and refuses to go on if it did not land:
  // a hover check that never hovered must not report green.
  const hoverRow = async (kind) => {
    const box = (await evaluate(READ)).box[kind];
    const inside = await evaluate(`(() => {
      const r = document.querySelector('.supportLink[data-kind="${kind}"]').getBoundingClientRect();
      return ${box.x} >= r.left && ${box.x} <= r.right && ${box.y} >= r.top && ${box.y} <= r.bottom && ${box.y} > 0 && ${box.y} < innerHeight;
    })()`);
    if (!inside) throw new Error(`the ${kind} row is not under the pointer at ${box.x},${box.y}`);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: box.x, y: box.y });
    await sleep(120);
    if (!(await evaluate(`document.querySelector('.supportLink[data-kind="${kind}"]').matches(":hover")`))) {
      throw new Error(`the pointer did not hover the ${kind} row`);
    }
  };

  // Nothing chosen: no answer.
  state = await evaluate(READ);
  expect(state, "star", "none", "a keycap answers with nothing chosen");
  expect(state, "bubble", "none", "a keycap answers with nothing chosen");

  // The pointer rests on "Gửi góp ý", the keyboard is on "Tặng sao".
  await hoverRow("bubble");
  // preventScroll: the pointer's row must stay where it was measured.
  await evaluate(`document.querySelector('.supportLink[data-kind="star"]').focus({ preventScroll: true })`);
  await sleep(250);
  state = await evaluate(READ);
  expect(state, "focused", "star", "the keyboard is not on the row this check put it on");
  expect(state, "star", "toss", "the focused row's keycap does not answer");
  expect(state, "bubble", "none", "a parked pointer answers while the keyboard is on another row");
  expect(state, "cup", "none", "the coffee keycap answers with nothing on it");
  expect(state, "shine", 1, "the focused row's sparks do not answer");
  expect(state, "dots", 0, "the parked pointer's typing dots answer too");

  // Lift the keyboard: the pointer answers again, and alone.
  await evaluate("document.activeElement && document.activeElement.blur()");
  await sleep(150);
  // A focus that scrolled the page would leave the pointer on another row.
  await hoverRow("bubble");
  await sleep(250);
  state = await evaluate(READ);
  expect(state, "bubble", "sayHi", "the pointer's keycap stops answering once the keyboard leaves");
  expect(state, "star", "none", "the row the pointer left still answers");

  // Away from every row: nothing answers.
  await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
  await sleep(300);
  state = await evaluate(READ);
  expect(state, "bubble", "none", "a keycap answers with the pointer away");
  expect(state, "dots", 0, "a reaction stays up with the pointer away");
  code = faults.length === 0 ? 0 : 1;
} catch (error) {
  faults.push(error.message);
} finally {
  try {
    client?.socket.close();
  } catch {
    // already gone
  }
  chrome.kill("SIGKILL");
  try {
    rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  } catch {
    // Chrome wrote its profile after the kill; the OS temp dir keeps it.
  }
}

if (faults.length) {
  console.log(`FAIL hover: ${faults.length} of 1 checks broken`);
  for (const fault of faults) console.log("  -", "hover :", fault);
} else {
  console.log("ok   hover: 1 check");
}
process.exit(code);
