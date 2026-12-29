// Inside the Tauri window: the OS draws the traffic lights, not the mock.
document.documentElement.classList.add('host-app');

// The VieKeys window app layer.
//
// It does four things and nothing else:
//   1. routes the sidebar and the tab strip to the six pages under `pages/`,
//      replacing the work area in place (no window reload, no second window),
//   2. renders the daemon's state and the config in the design's own surfaces
//      (status chip, footer, permission card, controls),
//   3. runs the typing test through `viekeys_core` in the app process, so it
//      works before any permission is granted,
//   4. persists a change by asking the Rust side to write config.json.
//
// Every value it prints comes from the app or from the daemon. Where a control
// has nothing behind it, it says so instead of pretending.

"use strict";

/* A failing front end must say so in the terminal, not only in a webview
 * console nobody has open. This line is the first thing the window runs. */
function report(message) {
  try {
    window.__TAURI__?.core?.invoke("log", { message });
  } catch {
    /* nothing to report to: the window says it itself */
  }
}
window.addEventListener("error", (event) => {
  report(`error: ${event.message} @${event.filename}:${event.lineno}:${event.colno}`);
});
report("script loaded");

/* ---- the routes ----------------------------------------------------------
 * A leaf or tab label maps to a page file. `null` is the shell's own panel:
 * `index.html` already is the Bộ gõ page, so it needs no copy under pages/. */
const NAV = {
  "Tổng quan": "tong-quan",
  "Bộ gõ": null,
  "Phím tắt": "phim-tat",
  "Gõ tắt": "go-tat",
  "Chuyển mã": "chuyen-ma",
  "Ứng dụng": "ung-dung",
  "Quyền truy cập": "quyen-truy-cap",
  "Giới thiệu": "gioi-thieu",
};

/* ---- the settings the design's controls edit ----------------------------- */
const METHODS = [
  ["telex", "Telex"],
  ["vni", "VNI"],
  ["simple_telex_1", "Simple Telex 1"],
  ["simple_telex_2", "Simple Telex 2"],
];
const ENCODINGS = [
  ["unicode", "Unicode"],
  ["tcvn3", "TCVN3 (ABC)"],
  ["vni_windows", "VNI Windows"],
  ["unicode_compound", "Unicode tổ hợp"],
  ["cp1258", "CP1258"],
];
const ORTHOGRAPHY = [
  [false, "Kiểu cũ: òa, úy"],
  [true, "Kiểu mới: oà, uý"],
];

/* Switch label → config field. A switch whose label is not here has no field
 * yet, and clicking it says so rather than flipping a value nobody reads. */
const SWITCHES = {
  "Kiểm tra chính tả": "spell_checking",
  "Khôi phục từ sai": "restore_if_wrong_spelling",
  "Bỏ dấu tự do": "free_mark",
  "Gõ nhanh Telex": "quick_telex",
  "Gõ tắt": "use_macro",
  "Nhớ theo ứng dụng": "remember_encoding",
};

/* Row title → what the row's popup cycles. */
const POPUPS = {
  "Kiểu gõ": { field: "method", values: METHODS },
  "Bảng mã": { field: "encoding", values: ENCODINGS },
  "Đặt dấu": { field: "modern_orthography", values: ORTHOGRAPHY },
};

const TAURI = window.__TAURI__;
const invoke = TAURI?.core?.invoke?.bind(TAURI.core);

/* ---- state --------------------------------------------------------------- */
let view = null; // the last render from Rust
let current; // page key on screen; undefined until the first route
const cache = new Map(); // page key → document text

/* The shell's own markup, so the Bộ gõ page is always the shipped design and
 * not a copy that drifts. Captured before the first swap. */
const shell = {
  work: document.querySelector(".work").outerHTML,
  tabs: document.querySelector(".tabs").innerHTML,
};

/* ---- boot --------------------------------------------------------------- */
async function boot() {
  if (!invoke) {
    say(
      "Cửa sổ này cần Tauri",
      "Chạy scripts/run-ui.sh để mở bản thật; tệp HTML mở trực tiếp không có bộ gõ.",
    );
    current = null;
    return;
  }
  current = null; // the shell's own Bộ gõ panel is what index.html shows

  // The first render must not depend on the subscription: a capability the app
  // forgot is one message, not a window stuck on the mock's default labels.
  try {
    const initial = await invoke("view");
    render(initial);
    if (initial.notice) say("Cấu hình vừa được thay", initial.notice);
  } catch (error) {
    say("Không đọc được trạng thái", error.toString());
  } finally {
    report("first render done");
  }

  try {
    await TAURI.event.listen("viekeys://view", (event) => render(event.payload));
  } catch (error) {
    say("Không nghe được cập nhật từ bộ gõ", error.toString());
  }
}

/* ---- routing ------------------------------------------------------------ */
async function route(key) {
  if (key === current) return;
  if (key === null) {
    restoreShell();
  } else {
    let text = cache.get(key);
    if (text === undefined) {
      text = await fetchPage(key);
      if (text === null) return;
      cache.set(key, text);
    }
    applyPage(text);
  }
  current = key;
  render();
}

async function fetchPage(key) {
  try {
    const response = await fetch(`pages/${key}.html`);
    if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
    return await response.text();
  } catch (error) {
    say("Không mở được trang này", `pages/${key}.html: ${error.message}`);
    return null;
  }
}

function applyPage(text) {
  const parsed = new DOMParser().parseFromString(text, "text/html");
  adoptStyle(parsed);
  adoptSymbols(parsed);
  const tabs = parsed.querySelector(".tabs");
  if (tabs) document.querySelector(".tabs").innerHTML = tabs.innerHTML;
  const work = parsed.querySelector(".work");
  if (!work) {
    say("Trang này thiếu khung", "Không có .work để thay vào cửa sổ.");
    return;
  }
  document.querySelector(".work").replaceWith(document.importNode(work, true));
}

function restoreShell() {
  const template = document.createElement("template");
  template.innerHTML = shell.work.trim();
  document.querySelector(".work").replaceWith(template.content.firstElementChild);
  document.querySelector(".tabs").innerHTML = shell.tabs;
  const style = document.getElementById("viekeys-page");
  if (style) style.textContent = "";
}

/* Each page is a self-contained document with the design's tokens; its style
 * goes in after the design's and before the app layer, so the app layer keeps
 * the last word on the surfaces it adds. */
function adoptStyle(parsed) {
  const text = [...parsed.head.querySelectorAll("style")]
    .map((style) => style.textContent)
    .join("\n");
  let style = document.getElementById("viekeys-page");
  if (!style) {
    style = document.createElement("style");
    style.id = "viekeys-page";
    const design = document.head.querySelector("style");
    design.after(style);
  }
  style.textContent = text;
}

/* Pages carry symbols the shell does not (i-pulse, i-swap, i-alert); they are
 * merged once into the shell's sprite so a swapped panel still draws. */
function adoptSymbols(parsed) {
  const sprite = document.querySelector("body > svg");
  if (!sprite) return;
  const known = new Set([...sprite.querySelectorAll("symbol")].map((s) => s.id));
  for (const symbol of parsed.querySelectorAll("body > svg symbol")) {
    if (known.has(symbol.id)) continue;
    sprite.append(document.importNode(symbol, true));
    known.add(symbol.id);
  }
}

/* ---- rendering ---------------------------------------------------------- */
function render(next) {
  if (next) view = next;
  if (!view) return;
  renderChrome(view);
  renderControls(view.config);
  renderTyping();
}

function renderChrome(next) {
  const daemon = next.daemon;

  const chip = document.querySelector("header .chip");
  if (chip) {
    const state =
      !daemon.connected ? "off" : daemon.health === "healthy" ? "on" : daemon.health === "degraded" ? "warn" : "bad";
    chip.dataset.state = state;
    const text = chip.querySelector(".dot")?.nextSibling;
    if (text) text.textContent = daemon.connected ? daemon.reason : "Bộ gõ chưa chạy";
    chip.title = daemon.connected
      ? `daemon: ${daemon.health} · quyền: ${daemon.permission}`
      : "Chưa có daemon trên máy: cửa sổ này vẫn dùng được";
  }

  const footer = document.querySelector("footer");
  if (footer) {
    const spans = footer.querySelectorAll("span");
    if (spans[0]) spans[0].textContent = label(METHODS, next.config.method);
    if (spans[1]) spans[1].textContent = label(ENCODINGS, next.config.encoding);
    if (spans[2]) spans[2].textContent = daemon.reason;
    const end = footer.querySelector(".end");
    if (end) {
      end.textContent = "VieKeys cho macOS";
      end.title = `Cấu hình: ${next.config_path}`;
    }
  }

  for (const [selector, text] of [
    ["[data-version]", next.version],
    ["[data-config-path]", next.config_path],
    ["[data-daemon]", daemon.reason],
  ]) {
    const element = document.querySelector(selector);
    if (element) element.textContent = text;
  }

  renderPermission(daemon);
}

function renderPermission(daemon) {
  const card = document.querySelector(".perm");
  if (!card) return;
  const permission = daemon.permission;
  card.hidden = permission === "granted";

  const said = {
    unknown: ["Bộ gõ chưa chạy", "Cửa sổ này dùng được ngay: cấp quyền chỉ cần cho việc bắt phím."],
    missing: ["VieKeys chưa được cấp quyền Trợ năng", "Chưa gõ được tiếng Việt trong ứng dụng khác."],
    partial: ["Đã cấp Trợ năng, còn thiếu Giám sát đầu vào", "Bật VieKeys trong Giám sát đầu vào để bắt được phím."],
    "stale-entry": ["Quyền cũ không còn hiệu lực", "Bản build đã đổi chữ ký nên macOS bỏ qua mục quyền cũ."],
    "revoked-while-running": ["Quyền vừa bị thu hồi", "Bộ gõ đã dừng bắt phím cho tới khi được cấp lại."],
  }[permission] ?? ["Chưa rõ quyền", daemon.reason];

  const heading = card.querySelector("h2");
  if (heading) heading.textContent = said[0];
  const lede = card.querySelector("p");
  if (lede) lede.textContent = said[1];

  const hint = card.querySelector("p.hint");
  if (hint) {
    hint.textContent =
      permission === "stale-entry"
        ? "Bấm Bắt đầu lại để xoá mục cũ rồi cấp lại."
        : "Kéo biểu tượng này vào danh sách, hoặc bấm +";
  }

  const primary = card.querySelector(".btns .btn.primary");
  if (primary) primary.dataset.pane = permission === "partial" ? "input-monitoring" : "accessibility";
}

function renderControls(config) {
  for (const button of document.querySelectorAll(".seg button")) {
    const text = button.textContent.trim();
    if (text !== "Tiếng Việt" && text !== "Tiếng Anh") continue;
    const on = (text === "Tiếng Anh") === (config.language === "english");
    button.setAttribute("aria-pressed", String(on));
  }

  for (const switch_ of document.querySelectorAll('.switch[role="switch"]')) {
    const field = SWITCHES[switch_.getAttribute("aria-label")];
    if (!field) continue;
    switch_.setAttribute("aria-checked", String(Boolean(config[field])));
    switch_.removeAttribute("aria-disabled");
    switch_.title = "";
  }

  for (const popup of document.querySelectorAll(".popup")) {
    const spec = popupSpec(popup);
    if (!spec) continue;
    popup.textContent = "";
    popup.append(document.createTextNode(label(spec.values, config[spec.field])));
    const chevron = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    chevron.setAttribute("class", "sm");
    const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
    use.setAttribute("href", "#i-chev");
    chevron.append(use);
    popup.append(chevron);
  }
}

/* ---- the typing test ---------------------------------------------------- */
async function renderTyping() {
  for (const composer of document.querySelectorAll(".composer")) {
    const input = composer.querySelector('input[aria-label="Gõ thử"]');
    if (!input) continue;
    let output = composer.querySelector(".composer-out");
    if (!output) {
      output = document.createElement("output");
      output.className = "composer-out";
      input.after(output);
    }
    if (!invoke) continue;
    try {
      const typed = await invoke("type_text", { text: input.value });
      output.textContent = typed.output;
      paintWord(typed);
    } catch (error) {
      output.textContent = "";
      say("Bộ gõ không chạy", error.toString());
    }
  }
}

/* The rail's "Từ đang gõ" card is real state, not a picture of it. */
function paintWord(typed) {
  const card = document.querySelector(".card.live");
  if (!card) return;
  const keys = card.querySelector(".keys");
  if (keys) {
    keys.replaceChildren(
      ...typed.keys.slice(-8).map((key) => {
        const kbd = document.createElement("kbd");
        kbd.textContent = key;
        return kbd;
      }),
    );
  }
  const word = card.querySelector(".word");
  if (word) {
    const strong = document.createElement("strong");
    strong.textContent = typed.word || "—";
    const span = document.createElement("span");
    span.textContent = `${label(METHODS, view.config.method)} · ${label(ENCODINGS, view.config.encoding)}`;
    word.replaceChildren(strong, span);
  }
}

/* ---- actions ------------------------------------------------------------ */
async function persist(mutate) {
  if (!view || !invoke) return;
  const next = JSON.parse(JSON.stringify(view.config));
  mutate(next);
  try {
    render(await invoke("set_config", { config: next }));
  } catch (error) {
    say("Không lưu được cấu hình", error.toString());
  }
}

function label(pairs, value) {
  return pairs.find(([key]) => key === value)?.[1] ?? String(value ?? "");
}

function nextIn(pairs, value) {
  const index = pairs.findIndex(([key]) => key === value);
  return pairs[(index + 1) % pairs.length][0];
}

function popupSpec(popup) {
  const row = popup.closest(".row");
  const title = row?.querySelector("div")?.childNodes[0]?.textContent?.trim();
  return title ? POPUPS[title] : undefined;
}

function labelOf(element) {
  return [...element.childNodes]
    .filter((node) => node.nodeType === Node.TEXT_NODE)
    .map((node) => node.textContent)
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
}

function say(title, detail, code) {
  let toast = document.getElementById("viekeys-toast");
  if (!toast) {
    toast = document.createElement("div");
    toast.id = "viekeys-toast";
    toast.className = "toast";
    document.body.append(toast);
  }
  const parts = [];
  const headline = document.createElement("b");
  headline.textContent = title;
  parts.push(headline);
  if (detail) {
    const line = document.createElement("i");
    line.textContent = detail;
    parts.push(line);
  }
  if (code) {
    const block = document.createElement("code");
    block.textContent = code;
    parts.push(block);
  }
  toast.replaceChildren(...parts);
  toast.hidden = false;
  clearTimeout(say.timer);
  say.timer = setTimeout(() => {
    toast.hidden = true;
  }, code ? 14000 : 4200);
}

/* ---- events ------------------------------------------------------------- */
document.addEventListener("click", (event) => {
  const target = event.target.closest("button, [draggable]");
  if (!target) return;

  const leaf = target.closest("nav .leaf");
  if (leaf) {
    const key = NAV[labelOf(leaf)];
    if (key !== undefined) {
      event.preventDefault();
      route(key);
    }
    return;
  }

  const tab = target.closest(".tabs .tab");
  if (tab) {
    const key = NAV[labelOf(tab)];
    if (key !== undefined) route(key);
    return;
  }

  const aria = target.getAttribute("aria-label") ?? "";
  if (aria === "Ẩn thanh bên") {
    document.body.classList.toggle("nav-hidden");
    return;
  }
  if (aria === "Phóng to") {
    TAURI?.window?.getCurrentWindow()?.toggleMaximize?.();
    return;
  }
  if (aria === "Đóng") {
    TAURI?.window?.getCurrentWindow()?.hide?.();
    return;
  }

  if (target.matches('.switch[role="switch"]')) {
    const field = SWITCHES[aria];
    if (!field) {
      say("Công tắc này chưa có trong config", `"${aria}" chưa phải một khoá của bộ gõ.`);
      return;
    }
    const on = target.getAttribute("aria-checked") === "true";
    persist((config) => {
      config[field] = !on;
    });
    return;
  }

  const segment = target.closest(".seg button");
  if (segment && ["Tiếng Việt", "Tiếng Anh"].includes(segment.textContent.trim())) {
    const language = segment.textContent.trim() === "Tiếng Anh" ? "english" : "vietnamese";
    persist((config) => {
      config.language = language;
    });
    return;
  }

  const popup = target.closest(".popup");
  if (popup) {
    const spec = popupSpec(popup);
    if (!spec) {
      say("Mục này thuộc trang mẫu", "Nó chưa nối vào một khoá nào của config.");
      return;
    }
    persist((config) => {
      config[spec.field] = nextIn(spec.values, config[spec.field]);
    });
    return;
  }

  const clear = target.closest(".composer .btn");
  if (clear) {
    const input = clear.closest(".composer").querySelector("input");
    if (input) {
      input.value = "";
      input.focus();
      renderTyping();
    }
    return;
  }

  if (target.closest(".perm")) {
    if (target.classList.contains("primary")) {
      const pane = target.dataset.pane ?? "accessibility";
      invoke?.("open_pane", { pane })
        .then((url) => say("Đã mở Cài đặt hệ thống", "Chọn VieKeys trong danh sách.", url))
        .catch((error) => say("Không mở được Cài đặt", error.toString()));
    } else {
      if (!invoke) return;
      invoke("reset_permission")
        .then((reset) =>
          say("Đã chép lệnh xoá mục quyền cũ", reset.explanation, reset.commands.join("\n")),
        )
        .catch((error) => say("Không chép được lệnh", error.toString()));
    }
    return;
  }

  if (target.matches(".tile")) {
    invoke?.("open_pane", { pane: "accessibility" }).catch(() => {});
    return;
  }

  if (target.matches(".search")) {
    say("Chưa có tìm kiếm", "Bản này chưa có ô tìm cài đặt; dùng thanh bên.");
    return;
  }
  if (aria === "Thẻ mới") {
    say("Chưa có thẻ mới", "Cửa sổ này chỉ có một thẻ.");
    return;
  }
  if (target.matches(".btn")) {
    say("Nút này thuộc trang mẫu", "Chưa có hành động nào đằng sau nó.");
  }
});


// The hotkey recorder is drawn only while it is recording. Opening a page must
// never look like the app is listening for a shortcut.
document.addEventListener("click", (event) => {
  const start = event.target.closest('[data-action="record-start"]');
  if (start) {
    const page = start.closest(".body") || document;
    const rec = page.querySelector("[data-recorder]");
    if (rec) {
      rec.hidden = false;
      start.hidden = true;
      rec.scrollIntoView({ block: "nearest" });
    }
    return;
  }
  const rec = event.target.closest("[data-recorder]");
  if (rec && event.target.closest(".btns .btn")) {
    rec.hidden = true;
    const start = (rec.closest(".body") || document).querySelector('[data-action="record-start"]');
    if (start) start.hidden = false;
  }
});

document.addEventListener("input", (event) => {
  if (event.target.matches('.composer input[aria-label="Gõ thử"]')) renderTyping();
});

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && view) {
    const toast = document.getElementById("viekeys-toast");
    if (toast) toast.hidden = true;
  }
});

boot();

/* TEMP selftest: drive the composer and the router, then removed. */
setTimeout(() => {
  const input = document.querySelector('.composer input');
  if (input) {
    input.value = "tieengs vieetj";
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }
}, 900);
setTimeout(() => {
  const leaf = [...document.querySelectorAll("nav .leaf")].find((l) => labelOf(l) === "Tổng quan");
  leaf?.click();
}, 3000);
setTimeout(() => {
  const leaf = [...document.querySelectorAll("nav .leaf")].find((l) => labelOf(l) === "Gõ tắt");
  leaf?.click();
}, 6000);
