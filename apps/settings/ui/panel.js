/* The menu-bar panel: a second window of the same app, 348 px wide, one page
 * at a time inside it. Same commands, same rules, its own paint. */

let view = null;
let macros = [];
let apps = [];
let installed = []; // every bundle on this Mac, so the title is a name not an id
let page = "home";
/* The shortcut recorder, shared with the window (`common.js`). */
const recorder = createRecorder({
  onHold: (hold) => invoke?.("hold_hotkeys", { hold })?.catch((error) => report(`hold_hotkeys: ${error}`)),
  onChange: () => {
    paintRecHint();
    open(page);
  },
  onRefuse: (text) => {
    recMessage = text;
    paintRecHint();
    clearTimeout(recTimer);
    recTimer = setTimeout(() => {
      recMessage = "";
      paintRecHint();
    }, 4000);
  },
  onSave: (packed, field) => {
    if (!field) return;
    persistField(field, withBeep(view?.config?.[field], packed));
    if (page !== "phim") open("phim");
  },
  onClear: (field) => {
    if (field) persistField(field, UNSET_CHORD);
  },
});
let recMessage = "";
let recTimer = 0;

const $ = (selector, node = document) => node.querySelector(selector);
const $$ = (selector, node = document) => [...node.querySelectorAll(selector)];
const esc = (text) =>
  String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function report(message) {
  try {
    invoke?.("log", { message });
  } catch {
    /* nothing to report to */
  }
}

function fail(title, error) {
  report(`${title}: ${error}`);
  $("#pg").insertAdjacentHTML(
    "afterbegin",
    `<div class="note" role="status"><span>${esc(title)}. Chi tiết đã ghi vào nhật ký của ứng dụng.</span></div>`,
  );
}

/* ---- reading and saving -------------------------------------------------- */
async function loadTables() {
  macros = (await invoke("macros")) ?? [];
  apps = (await invoke("apps")) ?? [];
}

async function persist(change) {
  try {
    const next = await save(change);
    if (next) view = next;
    return true;
  } catch (error) {
    // Kept for the caller: it redraws first, then says so (a note written now
    // would be rubbed out by that redraw).
    return error;
  }
}

async function persistField(field, value) {
  const saved = await persist((config) => {
    const path = field.split(".");
    let target = config;
    for (const key of path.slice(0, -1)) target = target[key];
    target[path[path.length - 1]] = value;
  });
  // Redrawn either way: a control left holding the value the engine refused is
  // a lie the person acts on (`verifier #302` item 4), and the redraw comes
  // before the sentence so the sentence survives (`verifier #314` item 3).
  if (saved !== true) view = await invoke("view").catch(() => view);
  open(page);
  if (saved !== true) fail("Không lưu được cài đặt", saved);
}

/* The app the person is typing in: the daemon's foreground app, unless that is
 * goKeys' own window (the panel taking focus must not rename itself). */
function targetApp() {
  const daemon = view?.daemon;
  const id = daemon?.foreground_app;
  if (!id || id.startsWith("com.centopw.")) return "Mọi ứng dụng";
  // The name the daemon's own render carries: correct before any app list has
  // loaded, and empty for a service that has no app the person opens.
  return daemon.foreground_app_name || "Mọi ứng dụng";
}

/* ---- markup -------------------------------------------------------------- */
const go = `<svg viewBox="0 0 12 12" width="12" height="12"><path d="M4.500 2.500L8 6l-3.500 3.500" fill="none" stroke="currentColor" stroke-width="1.500" stroke-linecap="round" stroke-linejoin="round"/></svg>`;

function opts(name, options, value, big) {
  const text = (key) => options.find(([pair]) => pair === key)?.[1] ?? key;
  return `<div class="opts${big ? " big" : ""}" role="radiogroup" aria-label="${esc(name)}">${options
    .map(
      ([key]) =>
        `<label><input type="radio" name="${esc(name)}" data-field="${esc(name)}" value="${esc(key)}"${
          key === value ? " checked" : ""
        }>${esc(text(key))}</label>`,
    )
    .join("")}</div>`;
}

function ticks(rows) {
  return `<div class="ticks">${rows
    .map(
      ([field, text, hint]) =>
        `<label class="ph" title="${esc(hint ?? "")}" data-d="${esc(hint ?? "")}"><input type="checkbox" data-field="${field}"${
          readField(view.config, field) ? " checked" : ""
        }>${esc(text)}</label>`,
    )
    .join("")}</div>`;
}

/* The panel's own words for an app's mode: the design's three short ones, where
 * the window has the full sentences. */
const PANEL_MODES = [
  ["vietnamese", "Việt"],
  ["english", "Anh"],
  ["excluded", "Tắt"],
];

function nav(id, text, value) {
  return `<button class="rw" data-p="${id}"><span>${esc(text)}</span><span class="quiet">${esc(value)}</span>${go}</button>`;
}

const SWITCH_GROUPS = {
  khi: [
    ["spell_checking", "Kiểm tra chính tả", "Không bỏ dấu cho từ sai vần"],
    ["restore_if_wrong_spelling", "Khôi phục từ sai", "Gõ windows vẫn ra windows, không thành ưindows"],
    ["free_mark", "Bỏ dấu tự do", "Dấu đứng yên khi gõ tiếp: hoafn ra hòan, không phải hoàn"],
    ["upper_case_first_char", "Viết hoa đầu câu", "Sau dấu chấm và khi xuống dòng"],
    ["quick_telex", "Gõ nhanh Telex", "cc ra ch, gg ra gi, nn ra ng"],
    ["quick_start_consonant", "Phụ âm đầu nhanh", "f ra ph, j ra gi. Với VNI, w ra qu"],
    ["quick_end_consonant", "Phụ âm cuối nhanh", "g ra ng, h ra nh, k ra ch"],
    ["allow_consonant_zfwj", "Phụ âm z, w, j, f", "Cho phép từ bắt đầu bằng z, w, j, f"],
  ],
  mac: [
    ["use_macro", "Dùng gõ tắt", "Thay từ viết tắt khi gõ"],
    ["auto_caps_macro", "Viết hoa theo cách gõ", "VN ra VIỆT NAM"],
    ["use_macro_in_english_mode", "Dùng cả khi gõ tiếng Anh", "Từ viết tắt vẫn được thay ở chế độ Anh"],
  ],
  app: [
    ["use_smart_switch_key", "Nhớ Việt / Anh từng ứng dụng", "Đổi ứng dụng là đổi chế độ"],
    ["remember_encoding", "Nhớ bảng mã từng ứng dụng", "Mỗi ứng dụng một bảng mã"],
  ],
  hold: [
    ["temp_off_spelling", "Giữ ⌃ để tạm tắt chính tả", "Chỉ cho từ đang gõ"],
    ["temp_off_open_key", "Giữ ⌘ để tạm tắt bộ gõ", "Từ đang gõ giữ nguyên như phím bấm"],
  ],
  sys: [
    ["launch_at_login", "Khởi động cùng máy", "Chạy sẵn trên thanh menu"],
    ["show_icon_on_dock", "Hiện trên Dock", "Luôn thấy biểu tượng goKeys"],
    ["gray_icon", "Biểu tượng xám", "Hợp với thanh menu một màu"],
  ],
};

const enabled = (rows) => rows.filter(([field]) => readField(view.config, field)).length;

const NAME = { khi: "Khi gõ", tat: "Gõ tắt", app: "Ứng dụng", phim: "Phím tắt", may: "Hệ thống" };

function chordCap(field, slot) {
  const active = recorder.active && recorder.field === field;
  const label = active ? recorder.label : storedChordLabel(view.config?.[field]);
  const shown = label === "chưa đặt" && !active ? "Đặt phím" : label;
  return `<button class="hk${active ? " rec" : ""}" data-hk="${slot}" aria-label="${esc(
    HOTKEYS[field],
  )}: ${esc(label)}">${esc(shown)}</button>`;
}

/* The line while a chord is recorded, or the refusal. It lives outside the
 * page, so a redraw cannot take it away. */
function paintRecHint() {
  const hint = document.getElementById("rec-hint");
  if (!hint) return;
  const said = recMessage || (recorder.active ? recorder.note : "");
  hint.hidden = !said;
  hint.textContent = said;
}

function macroRow(entry) {
  return `<li class="m${entry.enabled ? "" : " off"}" data-macro="${esc(entry.key)}"><input data-m="0" value="${esc(entry.key)}" aria-label="Viết tắt" spellcheck="false"><input data-m="1" value="${esc(
    entry.value,
  )}" aria-label="Thay bằng ${esc(entry.key)}" spellcheck="false"><button class="x" data-del="1" aria-label="Xoá ${esc(
    entry.key,
  )}"><svg viewBox="0 0 12 12" width="12" height="12"><path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg></button></li>`;
}

/* The stored row a control belongs to, by its list item's key — never by a
 * position, which a rename reorders (`verifier #314`). */
function rowOf(node) {
  const key = node.closest("li")?.dataset.macro;
  return key === undefined ? null : macros.find((entry) => entry.key === key) ?? null;
}

const PAGES = {
  home() {
    const granted = view.daemon.connected && view.daemon.permission === "granted";
    const old = view.daemon.paused_by_engine;
    const note = old ? `<div class="note" role="status"><span>${esc(old)} vẫn đang chạy nên goKeys tạm dừng gõ.</span><button class="go" data-go="predecessor">Thoát ${esc(
      old,
    )}</button></div>` : !view.daemon.connected
      ? `<div class="note" role="status"><span>Bộ gõ chưa chạy</span><button class="go" data-go="start">Bật goKeys</button></div>`
      : granted
        ? ""
        : `<div class="note" role="status"><span>Chưa có quyền Trợ năng</span><button class="go" data-go="pane">Mở Cài đặt</button></div>`;
    return `${note}${view.notice ? `<div class="note" role="status"><span>${esc(view.notice)}</span></div>` : ""}<div class="top"><h1>${esc(targetApp())}</h1><span class="quiet">đổi nhanh</span>${
      ""
    }<button class="hk" data-hk="0" aria-label="Đổi Việt / Anh: ${esc(storedChordLabel(view.config.switch_key_status))}">${esc(
      storedChordLabel(view.config.switch_key_status),
    )}</button></div>${opts("language", LANGS, view.config.language, true)}<h2>Kiểu gõ</h2>${opts(
      "method",
      METHODS,
      view.config.method,
    )}<div style="padding-top:8px"><div class="rw nb"><span>Bảng mã</span><select id="f-encoding" data-field="encoding" aria-label="Bảng mã">${ENCODINGS.map(
      ([key, text]) => `<option value="${esc(key)}"${view.config.encoding === key ? " selected" : ""}>${esc(text)}</option>`,
    ).join("")}</select></div>${nav("khi", "Khi gõ", `${enabled(SWITCH_GROUPS.khi)} đang bật`)}${nav(
      "tat",
      "Gõ tắt",
      `${macros.length} mục`,
    )}${nav("app", "Ứng dụng", `${apps.length} ứng dụng`)}${nav(
      "phim",
      "Phím tắt",
      storedChordLabel(view.config.switch_key_status),
    )}${nav("may", "Hệ thống", `${enabled(SWITCH_GROUPS.sys)} đang bật`)}<button class="rw" data-win><span>Mọi cài đặt</span><span class="hk">⌘,</span></button></div>`;
  },
  khi() {
    return `<h2 style="padding-top:0">Đặt dấu</h2>${opts(
      "tone",
      TONES,
      view.config.modern_orthography ? "modern" : "old",
    )}<h2>Khi gõ</h2>${ticks(SWITCH_GROUPS.khi.slice(0, 4))}<h2>Gõ nhanh</h2>${ticks(SWITCH_GROUPS.khi.slice(4))}`;
  },
  tat() {
    return `<form data-add><input id="m-key" aria-label="Viết tắt" placeholder="hn" autocomplete="off" spellcheck="false"><input id="m-value" aria-label="Thay bằng" placeholder="Hà Nội" autocomplete="off" spellcheck="false"><button class="go">Thêm</button></form><ul id="macros">${macros
      .map(macroRow)
      .join("")}</ul><div class="end">${ticks(SWITCH_GROUPS.mac)}</div>`;
  },
  app() {
    const named = apps.filter((entry) => entry.name);
    const rows = named.length
      ? named
          .map(
            (entry) =>
              `<div class="rw"><span>${esc(entry.name)}</span><select data-app="${esc(entry.id)}" aria-label="Cách gõ cho ${esc(
                entry.name,
              )}">${PANEL_MODES.map(
                ([key, text]) =>
                  `<option value="${esc(key)}"${
                    (entry.excluded ? "excluded" : entry.language || "vietnamese") === key ? " selected" : ""
                  }>${esc(text)}</option>`,
              ).join("")}</select></div>`,
          )
          .join("")
      : `<p class="quiet">Chưa có ứng dụng nào. Thêm trong cửa sổ Mọi cài đặt.</p>`;
    return `${rows}<div class="end">${ticks(SWITCH_GROUPS.app)}</div>`;
  },
  phim() {
    return `<div class="rw"><span>Đổi Việt / Anh</span>${chordCap("switch_key_status", 0)}</div><label class="ph" data-d="Một tiếng ngắn khi đổi Việt / Anh"><input type="checkbox" id="beep"${(view.config?.switch_key_status ?? 0) & 0x8000 ? " checked" : ""}>Âm thanh khi đổi V/E</label><div class="rw"><span>Chuyển mã nhanh</span>${chordCap(
      "convert_hotkey",
      1,
    )}</div><div class="end">${ticks(SWITCH_GROUPS.hold)}</div><div class="end"><button class="rw nb" data-clip><span>Chuyển mã clipboard ngay</span></button></div>`;
  },
  may() {
    const granted = view.daemon.connected && view.daemon.permission === "granted";
    return `${ticks(SWITCH_GROUPS.sys)}<div class="end"><div class="rw nb"><span>Quyền Trợ năng</span><span class="quiet">${
      !view.daemon.connected ? "chưa kiểm tra" : granted ? "Đã cấp" : "Chưa cấp"
    }</span></div><button class="rw" data-quit><span>Thoát goKeys</span></button></div>`;
  },
};

/* ---- painting ------------------------------------------------------------ */
function focusSnapshot() {
  const active = document.activeElement;
  if (!active || active === document.body || !$("#pg").contains(active)) return null;
  const { field, p, hk, app, id } = active.dataset;
  return { field, p, hk, app, id, value: active.value };
}

function restoreFocus(snapshot) {
  if (!snapshot) return;
  const all = $$("#pg input, #pg select, #pg button");
  const match =
    all.find((node) => snapshot.field && node.dataset.field === snapshot.field && node.value === snapshot.value) ??
    all.find((node) => snapshot.field && node.dataset.field === snapshot.field) ??
    all.find((node) => snapshot.p && node.dataset.p === snapshot.p) ??
    all.find((node) => snapshot.hk !== undefined && node.dataset.hk === snapshot.hk) ??
    all.find((node) => snapshot.app && node.dataset.app === snapshot.app) ??
    (snapshot.id ? document.getElementById(snapshot.id) : null);
  match?.focus();
}

function open(next) {
  const from = page;
  const focus = focusSnapshot();
  page = PAGES[next] ? next : "home";
  const body = $("#pg");
  body.className = "page";
  void body.offsetWidth;
  if (from !== page) body.classList.add(page === "home" ? "back" : "fwd");
  body.innerHTML =
    page === "home"
      ? ""
      : `<div class="top"><button class="bk" data-p="home" aria-label="Quay lại"><svg viewBox="0 0 12 12" width="14" height="14"><path d="M7.500 2.500L4 6l3.500 3.500" fill="none" stroke="currentColor" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/></svg></button><h1>${NAME[page]}</h1></div>`;
  body.insertAdjacentHTML("beforeend", PAGES[page]());
  body.scrollTop = 0;
  if (from !== page) {
    if (page === "home") $(`[data-p="${from}"]`)?.focus();
    else $(".bk")?.focus();
  } else {
    restoreFocus(focus);
  }
  painted = signature();
  fit();
}

/* The window is exactly as tall as the page: no scrollbar inside a menu-bar
 * panel, and no empty space under a short one. */
let fitTimer = 0;
function fit() {
  clearTimeout(fitTimer);
  fitTimer = setTimeout(() => {
    if (!invoke) return;
    // The page box is as tall as its content (`align-self:start`), so its own
    // border box is the height to ask for — `scrollHeight` only ever grows.
    const height = Math.ceil($("#pg").getBoundingClientRect().height + 2);
    // The home page's height is remembered by the Rust side: the tray click
    // opens the panel with it instead of with whatever page was last tall.
    invoke("resize_panel", { height, home: page === "home" }).catch((error) =>
      report(`resize_panel: ${error}`),
    );
  }, 16);
}

/* ---- the chords ---------------------------------------------------------- */
function paintChords() {
  $$("[data-hk]").forEach((button) => {
    const slot = Number(button.dataset.hk);
    const field = slot === 0 ? "switch_key_status" : "convert_hotkey";
    const active = recorder.active && recorder.field === field;
    const label = active ? recorder.label : storedChordLabel(view.config?.[field]);
    button.textContent = label;
    button.classList.toggle("rec", active);
    button.setAttribute("aria-label", `${HOTKEYS[field]}: ${label}`);
  });
}

/* Keys belong to the recorder while it listens; the panel is a page of its own,
 * so its listener is its own. */
document.addEventListener("keydown", (event) => {
  if (recorder.keydown(event)) event.stopPropagation();
});
document.addEventListener("keyup", (event) => {
  if (recorder.keyup(event)) event.stopPropagation();
});
document.addEventListener(
  "pointerdown",
  (event) => {
    if (recorder.active && !event.target.closest?.("[data-hk], .warnline")) recorder.blur();
  },
  true,
);
window.addEventListener("blur", () => recorder.blur());

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    if (page !== "home") open("home");
    else invoke?.("hide_panel").catch((error) => report(`hide_panel: ${error}`));
  }
});

/* ---- the page's controls ------------------------------------------------- */
document.addEventListener("click", (event) => {
  const target = event.target;
  const nav = target.closest("[data-p]");
  if (nav) return open(nav.dataset.p);
  if (target.closest("[data-win]")) {
    invoke("open_settings").catch((error) => report(`open_settings: ${error}`));
    return;
  }
  const hk = target.closest("[data-hk]");
  if (hk) {
    const field = Number(hk.dataset.hk) === 0 ? "switch_key_status" : "convert_hotkey";
    if (recorder.active && recorder.field === field) recorder.cancel();
    else {
      recMessage = "";
      recorder.start(field);
    }
    paintRecHint();
    return open(page);
  }
  const beep = target.closest("#beep");
  if (beep) {
    const stored = view?.config?.switch_key_status ?? 0;
    persistField("switch_key_status", ((stored & ~0x8000) | (beep.checked ? 0x8000 : 0)) >>> 0);
    return;
  }
  const quit = target.closest("[data-quit]");
  if (quit) {
    invoke("quit_gokeys").catch((error) => report(`quit: ${error}`));
    return;
  }
  const clip = target.closest("[data-clip]");
  if (clip) {
    invoke("clipboard_convert").catch((error) => report(`clipboard_convert: ${error}`));
    return;
  }
  const pane = target.closest("[data-go]");
  if (pane) {
    const action = pane.dataset.go;
    if (action === "start") invoke("retry_daemon").catch((error) => report(`retry_daemon: ${error}`));
    else if (action === "predecessor") {
      invoke("quit_predecessor").catch((error) => {
        report(`quit_predecessor: ${error}`);
        // The daemon's own refusal, on screen: the person pressed a button and
        // is owed the answer, not silence.
        $("#pg").insertAdjacentHTML(
          "afterbegin",
          `<div class="note" role="status"><span>${esc(String(error))}</span></div>`,
        );
      });
    }
    else invoke("open_pane", { pane: "accessibility" }).catch((error) => report(`open_pane: ${error}`));
    return;
  }
  const remove = target.closest("button[data-del]");
  if (remove) {
    const gone = rowOf(remove);
    if (gone) deleteMacro(gone.key);
    return;
  }
});

document.addEventListener("change", (event) => {
  const target = event.target;
  if (target.matches("input[type=radio][data-field]")) {
    const field = target.dataset.field;
    const value = field === "tone" ? target.value === "modern" : target.value;
    const name = field === "tone" ? "modern_orthography" : field;
    persistField(name, value);
    return;
  }
  if (target.matches("input[type=checkbox][data-field]")) {
    persistField(target.dataset.field, target.checked);
    return;
  }
  if (target.matches("select[data-field]")) {
    persistField(target.dataset.field, target.value);
    return;
  }
  if (target.matches("select[data-app]")) {
    const id = target.dataset.app;
    const row = apps.find((entry) => entry.id === id);
    if (!row) return;
    const mode = target.value;
    saveApp({ ...row, excluded: mode === "excluded", language: mode === "excluded" ? "" : mode })
      .then((rows) => {
        apps = rows;
        open(page);
      })
      .catch((error) => fail("Không lưu được ứng dụng", error));
    return;
  }
  if (target.dataset.m !== undefined) {
    const row = rowOf(target);
    if (!row) return open(page);
    if (target.dataset.m === "0") {
      const key = target.value.trim().toLowerCase();
      if (!key || key === row.key) return open(page);
      // The new key is stored first; the old one goes only once that save
      // succeeded, so a refused rename loses nothing.
      const old = row.key;
      writeMacro({ ...row, key }).then((saved) => saved && deleteMacro(old));
    } else {
      writeMacro({ ...row, value: target.value });
    }
  }
});

document.addEventListener("submit", (event) => {
  const form = event.target;
  if (!form.matches("form[data-add]")) return;
  event.preventDefault();
  const key = $("#m-key").value.trim().toLowerCase();
  const value = $("#m-value").value.trim();
  if (!key || !value) return;
  writeMacro({ key, value, enabled: true });
});

/** Store one row; the answer is the table the engine has now. */
async function writeMacro(row) {
  let trouble = null;
  try {
    macros = await saveMacro(row);
  } catch (error) {
    trouble = error;
    // Straight back to what is stored: a control left holding a value the
    // engine refused is a lie the person acts on.
    await loadTables().catch(() => {});
  }
  // Redrawn FIRST: `fail` writes into #pg, and a redraw after it would rub the
  // note out (`verifier #314` item 3).
  open(page);
  if (trouble) fail("Không lưu được bảng gõ tắt", trouble);
  return !trouble;
}

async function deleteMacro(key) {
  let trouble = null;
  try {
    macros = await dropMacro(key);
  } catch (error) {
    trouble = error;
    await loadTables().catch(() => {});
  }
  open(page);
  if (trouble) fail("Không xoá được mục gõ tắt", trouble);
  return !trouble;
}

/* A visible panel is polled four times a second; the Việt/Anh on it is never
 * the one from two seconds ago. */
function tellVisible() {
  invoke("set_visible", { surface: "panel", visible: document.visibilityState === "visible" })?.catch(
    (error) => report(`set_visible: ${error}`),
  );
}

/* ---- boot ---------------------------------------------------------------- */
async function boot() {
  if (!invoke) {
    document.body.textContent = "Bảng này cần Tauri: chạy scripts/run-ui.sh.";
    return;
  }
  try {
    view = await invoke("view");
    await loadTables();
    // The title is the app the person is typing in: ask the bundles on this Mac
    // what that id is called, so the panel never shows "Slackmacgap".
    installed = (await invoke("installed_apps").catch(() => [])) ?? [];
  } catch (error) {
    fail("Không đọc được trạng thái", error);
    return;
  }
  // `?p=` is only for the checks' own renders; a real panel always opens at
  // the top.
  const start = new URLSearchParams(location.search).get("p");
  open(PAGES[start] ? start : "home");
  try {
    await TAURI.event.listen("gokeys://view", async (event) => {
      view = event.payload;
      // The tables live outside the render and change from the window too; a
      // copy read at boot would both hide those changes and write them away on
      // the next edit.
      await loadTables().catch((error) => report(`loadTables: ${error}`));
      // The poll repaints only when something it draws changed: a repaint under
      // an open menu or a focused control would take both away.
      if (signature() !== painted) open(page);
      else fit();
    });
    // A click on the icon while the panel is open closes it; a fresh open
    // starts at the top, whatever page was left from last time.
    await TAURI.event.listen("gokeys://panel", () => {
      // A fresh open is also the end of any recording: the hold must go.
      recorder.cancel();
      recMessage = "";
      open("home");
    });
  } catch (error) {
    report(`listen: ${error}`);
  }
  tellVisible();
  document.addEventListener("visibilitychange", () => {
    // A panel that goes away (a click elsewhere, the icon again) is no place to
    // keep a shortcut recorded: the hold must not outlive it.
    if (document.visibilityState !== "visible") recorder.blur();
    tellVisible();
  });
  document.fonts?.ready.then(fit);
}

/* What the page on screen is made of, so an unchanged poll costs nothing. */
let painted = "";

function signature() {
  return JSON.stringify([
    page,
    view.notice,
    view.config,
    view.daemon.connected,
    view.daemon.permission,
    view.daemon.foreground_app,
    // The old-engine pause is a note on the first page, so a repaint has to
    // happen when it starts or ends — otherwise the button outlives the app it
    // names, and the note never appears while the panel is open.
    view.daemon.paused_by_engine,
    apps.map((entry) => [entry.id, entry.name, entry.language, entry.encoding, entry.excluded]),
    macros.map((entry) => [entry.key, entry.value, entry.enabled]),
  ]);
}

boot();
