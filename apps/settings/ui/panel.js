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
    // ⌫ clears the keys, not the sound: the beep is the person's other choice
    // and lives in the same value (`withBeep` keeps it for a recording).
    if (field) persistField(field, withBeep(view?.config?.[field], UNSET_CHORD));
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
  if (!id || id.startsWith("com.centopw.")) return "Tất cả ứng dụng";
  // The name the daemon's own render carries: correct before any app list has
  // loaded, and empty for a service that has no app the person opens.
  return daemon.foreground_app_name || "Tất cả ứng dụng";
}

/* ---- markup -------------------------------------------------------------- */
const go = `<svg viewBox="0 0 12 12" width="12" height="12"><path d="M4.500 2.500L8 6l-3.500 3.500" fill="none" stroke="currentColor" stroke-width="1.500" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
const pencil = `<svg viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M12.5 3.8l3.7 3.7L7 16.7l-4 .8.8-4z"/></svg>`;
const ICONS = {
  khi: `<svg viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 5.5h8M3 10h5.5M3 14.5h4"/><path d="M12 13.6l2 2 3.6-4.2"/></svg>`,
  tat: pencil,
  app: `<svg viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="5.5" height="5.5" rx="1.2"/><rect x="11.5" y="3" width="5.5" height="5.5" rx="1.2"/><rect x="3" y="11.5" width="5.5" height="5.5" rx="1.2"/><rect x="11.5" y="11.5" width="5.5" height="5.5" rx="1.2"/></svg>`,
  phim: `<svg viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 7.5h5v5h-5z"/><path d="M7.5 7.5V5.8a2.3 2.3 0 1 0-2.3 2.3h2.3M12.5 7.5V5.8a2.3 2.3 0 1 1 2.3 2.3h-2.3M7.5 12.5v1.7a2.3 2.3 0 1 1-2.3-2.3h2.3M12.5 12.5v1.7a2.3 2.3 0 1 0 2.3-2.3h-2.3"/></svg>`,
  may: `<svg viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h8M14 6h3M3 14h3M9 14h8"/><circle cx="12.5" cy="6" r="1.6"/><circle cx="7" cy="14" r="1.6"/></svg>`,
};

/* A row of choices as our own buttons: no native radio is left on either page,
 * and the chosen one is painted from the config (`paintChoices`). */
function opts(field, name, options, value, big) {
  return `<div class="opts${big ? " big" : ""}" role="radiogroup" aria-label="${esc(name)}">${options
    .map(
      ([key, text, detail]) =>
        `<button type="button" role="radio" class="opt" data-choice="${esc(field)}" data-value="${esc(key)}" data-tip="${esc(
          detail || text,
        )}" aria-checked="${key === value}" tabindex="${key === value ? 0 : -1}">${esc(text)}</button>`,
    )
    .join("")}</div>`;
}

function ticks(rows) {
  return `<div class="ticks">${rows
    .map(
      ([field, label, tip]) =>
        `<label class="ph" data-tip="${esc(tip || label)}"><input type="checkbox" data-field="${field}"${
          readField(view.config, field) ? " checked" : ""
        }${field === "learn_typing" && !view.config.smart_typing ? " disabled" : ""}>${esc(label)}</label>`,
    )
    .join("")}</div>`;
}

/* The rows a page lists, from the one copy table (`copy.js`). */
const GROUPS = {
  khi: () => T.khi,
  nhanh: () => T.nhanh,
  app: () => T.app,
  sua: () => T.sua,
  mac: () => T.macroToggles,
  hold: () => T.hold,
  sys: () => T.system,
};

/* An app's mode in the panel's short words, the same three the sheet names. */
const PANEL_MODES = T.appModes.map(([value, label]) => [value, label]);

function nav(id, text, value) {
  return `<button class="rw" data-p="${id}">${ICONS[id] ?? ""}<span>${esc(text)}</span><span class="quiet">${esc(value)}</span>${go}</button>`;
}

const NAME = {
  khi: T.h_khi,
  tat: T.h_tat,
  app: T.pages.app,
  phim: T.h_phim,
  may: T.h_may,
};

function chordCap(field, slot) {
  const active = recorder.active && recorder.field === field;
  const label = active ? recorder.label : storedChordLabel(view.config?.[field]);
  const shown = label === "chưa đặt" && !active ? T.record.unset : label;
  return `<button class="hk${active ? " rec" : ""}" data-hk="${slot}" aria-label="${esc(
    T.hotkey[field],
  )}: ${esc(label)}" data-tip="${esc(
    field === "switch_key_status" ? T.phim[0][1] : T.phim[1][1],
  )}">${esc(shown)}</button>`;
}

/* The line while a chord is recorded, or the refusal. It lives outside the
 * page, so a redraw cannot take it away. */
function paintRecHint() {
  const hint = document.getElementById("rec-hint");
  if (!hint) return;
  const said = recMessage || (recorder.active ? `${T.record.recording} ${T.record.hint}` : "");
  hint.hidden = !said;
  hint.textContent = said;
}

function macroRow(entry) {
  return `<li class="m${entry.enabled ? "" : " off"}" data-macro="${esc(entry.key)}"><input data-m="0" value="${esc(
    entry.key,
  )}" aria-label="${esc(T.macro.keyField)}" spellcheck="false"><input data-m="1" value="${esc(
    entry.value,
  )}" aria-label="${esc(T.macro.valueField)}" spellcheck="false"><button class="x" data-del="1" aria-label="Xóa ${esc(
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
    const removal = view.daemon.connected && view.daemon.permission === "partial";
    const old = view.daemon.paused_by_engine;
    const notices = [];
    if (old) {
      const n = T.notice.engine(old);
      notices.push(
        `<div class="note" role="status"><span>${esc(n.title)}. ${esc(n.detail)}</span><button class="go" data-go="predecessor">${esc(
          n.go,
        )}</button></div>`,
      );
    } else if (!view.daemon.connected) {
      notices.push(
        `<div class="note" role="status"><span>${esc(T.notice.offline.title)}</span><button class="go" data-go="start">${esc(
          T.notice.offline.go,
        )}</button></div>`,
      );
    } else if (!granted) {
      const n = view.daemon.permission === "partial" ? T.notice.partial : T.notice.permission;
      notices.push(
        `<div class="note" role="status"><span>${esc(n.title)}</span><button class="go" data-go="guide">${esc(
          T.guide.open,
        )}</button></div>`,
      );
    }
    if (view.notice) notices.push(`<div class="note" role="status"><span>${esc(view.notice)}</span></div>`);
    // Never "Tất cả ứng dụng": with per-app memory off, or the app unknown, the
    // title is the panel's own name for what it sets.
    const title = targetApp();
    return `${notices.join("")}<div class="top"><div class="headtext"><small>${esc(
      granted ? T.panel.typingIn : removal ? T.panel.waitingRemove : T.panel.waiting,
    )}</small><h1>${esc(title)}</h1></div><button class="hk" data-hk="0" data-tip="${esc(
      T.phim[0][1],
    )}" aria-label="${esc(T.hotkey.switch_key_status)}">${esc(storedChordLabel(view.config.switch_key_status)    )}</button></div>${opts(
      "language",
      T.panel.languageLabel,
      T.language,
      view.config.language,
      true,
    )}<div class="rows"><div class="row"><span class="name">${esc(
      T.panel.methodHeading,
    )}</span><button class="gk-box" id="f-method" type="button"></button></div><div class="row"><span class="name">${esc(
      T.panel.encodingLabel,
    )}</span><button class="gk-box" id="f-encoding" type="button"></button></div></div><div class="links">${nav(
      "khi",
      T.h_khi,
      "",
    )}${nav("tat", T.h_tat, T.panel.rows.tat(macros.length))}${nav(
      "app",
      T.pages.app,
      T.panel.rows.app(apps.filter((entry) => entry.name).length),
    )}${nav("phim", T.h_phim, "")}${nav("may", T.h_may, "")}</div><div class="foot"><span class="brand"><img class="logo" src="logo.svg" alt="" width="26" height="26">goKeys</span><button class="panelLink" data-win>${esc(
      T.panel.allSettings,
    )}${go}</button></div>`;
  },
  khi() {
    return `<h2 style="padding-top:0">${esc(T.panel.toneLabel)}</h2>${opts(
      "tone",
      T.panel.toneLabel,
      T.tone,
      view.config.modern_orthography ? "modern" : "old",
    )}<h2>${esc(T.h_khi)}</h2>${ticks(T.khi)}<h2>${esc(T.advancedHeading)}</h2>${ticks([
      ...T.advanced,
      ...T.nhanh,
    ])}`;
  },
  tat() {
    return `<form data-add><input id="m-key" autocomplete="off" spellcheck="false" placeholder="hn" data-tip="${esc(
      T.macro.keyField,
    )}" aria-label="${esc(T.macro.keyField)}"><input id="m-value" autocomplete="off" spellcheck="false" placeholder="Hà Nội" data-tip="${esc(
      T.macro.valueField,
    )}" aria-label="${esc(T.macro.valueField)}"><button class="go" type="submit">${esc(
      T.macro.add,
    )}</button></form><ul id="macros">${macros.map(macroRow).join("")}</ul><div class="end">${ticks(T.macroToggles)}</div>`;
  },
  app() {
    const named = apps.filter((entry) => entry.name);
    const rows = named.length
      ? named
          .map(
            (entry) =>
              `<div class="rw"><span>${esc(entry.name)}</span><button class="gk-box" type="button" data-app="${esc(
                entry.id,
              )}" aria-label="${esc(entry.name)}"></button></div>`,
          )
          .join("")
      : `<p class="quiet">${esc(T.panel.appsEmpty)}</p>`;
    return `${rows}<div class="end">${ticks(T.app)}</div>`;
  },
  phim() {
    return `<div class="rw"><span>${esc(T.hotkey.switch_key_status)}</span>${chordCap(
      "switch_key_status",
      0,
    )}</div><div class="rw"><span>${esc(T.hotkey.convert_hotkey)}</span>${chordCap(
      "convert_hotkey",
      1,
    )}</div><label class="ph" data-tip="${esc(T.beep[2])}"><input type="checkbox" id="beep"${
      (view.config?.switch_key_status ?? 0) & 0x8000 ? " checked" : ""
    }>${esc(T.beep[1])}</label><div class="end">${ticks(T.hold)}</div><div class="end"><button class="rw nb" data-clip data-tip="${esc(
      T.convert.tip,
    )}"><span>${esc(T.convert.run)}</span></button></div>`;
  },
  may() {
    const granted = view.daemon.connected && view.daemon.permission === "granted";
    const words = T.permissionWord;
    return `${ticks(T.system)}<div class="end"><div class="rw nb"><span>${esc(
      platWords().accessibility,
    )}</span><span class="quiet">${esc(
      !view.daemon.connected ? words.unknown : granted ? words.granted : words.missing,
    )}</span></div><button class="rw" data-quit data-tip="Tắt goKeys và bộ gõ"><span>${esc(
      T.panel.quit,
    )}</span></button></div>`;
  },
};

/* The chosen words of a row of choices, from the config. */
function paintChoices() {
  for (const [field, value] of [
    ["language", view.config.language],
    ["method", view.config.method],
    [
      "tone",
      view.config.modern_orthography ? "modern" : "old",
    ],
  ]) {
    const buttons = $$(`[data-choice="${field}"]`);
    for (const button of buttons) {
      const chosen = button.dataset.value === value;
      button.setAttribute("aria-checked", chosen ? "true" : "false");
      button.tabIndex = chosen ? 0 : -1;
    }
    if (buttons.length && !buttons.some((button) => button.tabIndex === 0)) buttons[0].tabIndex = 0;
  }
}

/* The method and encoding boxes and the per-app mode boxes are our own
 * listboxes. */
function paintMenus() {
  Menu.set($("#f-method"), {
    label: T.panel.methodHeading,
    options: T.method.map(([value, label, detail]) => ({ value, label, detail })),
    value: view.config.method,
    onChange: (value) => persistField("method", value),
  });
  Menu.set($("#f-encoding"), {
    label: T.panel.encodingLabel,
    options: T.encoding.map(([value, label, detail]) => ({ value, label, detail })),
    value: view.config.encoding,
    onChange: (value) => persistField("encoding", value),
  });
  for (const box of $$("[data-app]")) {
    const id = box.dataset.app;
    const entry = apps.find((row) => row.id === id);
    if (!entry) continue;
    Menu.set(box, {
      label: T.panel.rows.app(0).replace("0 ", ""),
      options: T.appModes.map(([value, label]) => ({ value, label })),
      value: entry.excluded ? "excluded" : entry.language || "vietnamese",
      onChange: (mode) =>
        saveApp({ ...entry, excluded: mode === "excluded", language: mode === "excluded" ? "" : mode })
          .then((rows) => {
            apps = rows;
            open(page);
          })
          .catch((error) => fail("Lưu ứng dụng", error)),
    });
  }
}

/* ---- painting ------------------------------------------------------------ */
function focusSnapshot() {
  const active = document.activeElement;
  if (!active || active === document.body || !$("#pg").contains(active)) return null;
  const { field, p, hk, app, id, choice } = active.dataset;
  return { field, p, hk, app, id, choice, value: active.value, picked: active.dataset.value };
}

function restoreFocus(snapshot) {
  if (!snapshot) return;
  const all = $$("#pg input, #pg select, #pg button");
  const match =
    all.find((node) => snapshot.field && node.dataset.field === snapshot.field && node.value === snapshot.value) ??
    all.find((node) => snapshot.field && node.dataset.field === snapshot.field) ??
    all.find(
      (node) =>
        snapshot.choice &&
        node.dataset.choice === snapshot.choice &&
        node.dataset.value === snapshot.picked,
    ) ??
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
  paintChoices();
  paintMenus();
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
    // The page box is as tall as its content (`align-self:start`), but no taller
    // than the window (`max-height:100%`): once the content is cut, its border
    // box reports the window's height, so the panel could shrink and never grow
    // (`person: 348x450, a scroll bar, the page cut below Phím tắt`).
    // `scrollHeight` is the content's own height whatever the window does;
    // the larger of the two shrinks with the content and grows past the window.
    const box = $("#pg");
    const height = Math.ceil(Math.max(box.getBoundingClientRect().height, box.scrollHeight) + 2);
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

/* The panel's radio pairs take arrow keys and Home/End, with one tab stop:
 * the same behaviour as the window's language pair. */
document.addEventListener("keydown", (event) => {
  const group = event.target.closest?.(".opts");
  if (!group) return;
  const buttons = $$(".opt", group);
  const target = radioTarget(event, buttons);
  if (!target) return;
  for (const button of buttons) button.tabIndex = button === target ? 0 : -1;
  target.focus();
  target.click();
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
  const choice = target.closest("[data-choice]");
  if (choice) {
    const field = choice.dataset.choice;
    const value = choice.dataset.value;
    // The chosen word is painted at once; a refused save brings the stored one
    // back with the next view (`persistField`).
    for (const each of $$(`[data-choice="${field}"]`)) {
      each.setAttribute("aria-checked", each === choice ? "true" : "false");
    }
    persistField(field === "tone" ? "modern_orthography" : field, field === "tone" ? value === "modern" : value);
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
    else if (action === "guide") openSetup("access").catch((error) => report(`open_setup: ${error}`));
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
  if (target.matches("input[type=checkbox][data-field]")) {
    persistField(target.dataset.field, target.checked);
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
