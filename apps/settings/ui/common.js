/* What the window and the menu-bar panel both need: the settings' words, the
 * one way to read and write them, and the shortcut arithmetic. No DOM here. */

/* The ✕ of every row that can be deleted. */
const CROSS = `<svg viewBox="0 0 12 12" width="12" height="12"><path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>`;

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
const LANGS = [
  ["vietnamese", "Tiếng Việt"],
  ["english", "Tiếng Anh"],
];
/* The tone row is the config's `modern_orthography` flag: "oà, uý" is the
 * modern placement (mark on the last vowel), "òa, úy" the old one. */
const TONES = [
  ["old", "òa, úy"],
  ["modern", "oà, uý"],
];
const CASES = [
  ["none", "giữ nguyên"],
  ["upper", "HOA toàn bộ"],
  ["lower", "thường toàn bộ"],
  ["first_letter", "Hoa đầu câu"],
  ["each_word", "Hoa mỗi từ"],
];
const APP_MODES = [
  ["vietnamese", "Gõ tiếng Việt"],
  ["english", "Gõ tiếng Anh"],
  ["excluded", "Không gõ"],
];

/* The system's appearance, and only that: the design has one look in light and
 * the same in dark. `?t=` is what the layout checks render both with; nothing
 * in the product reads a query. */
const scheme = matchMedia("(prefers-color-scheme: dark)");
const paintScheme = () => {
  document.documentElement.dataset.t = scheme.matches ? "dark" : "light";
};
paintScheme();
scheme.addEventListener?.("change", paintScheme);
const forcedScheme = new URLSearchParams(location.search).get("t");
if (forcedScheme === "dark" || forcedScheme === "light") {
  document.documentElement.dataset.t = forcedScheme;
}

const TAURI = window.__TAURI__;
const invoke = TAURI?.core?.invoke?.bind(TAURI.core);

function label(pairs, value) {
  return pairs.find(([key]) => key === value)?.[1] ?? String(value ?? "");
}

/* One value by dotted path, e.g. `convert.from`. */
function readField(config, field) {
  let value = config;
  for (const key of field.split(".")) value = value?.[key];
  return value;
}

/* The config with one dotted path replaced — a copy, because the save compares
 * against what is on screen and the current one stays as it is until the write
 * returns. */
function withField(config, field, value) {
  const next = JSON.parse(JSON.stringify(config));
  const path = field.split(".");
  let target = next;
  for (const key of path.slice(0, -1)) target = target[key];
  target[path[path.length - 1]] = value;
  return next;
}

/* Save one change and hand back the render it produced.
 *
 * The patch is the difference between what the window was showing and the new
 * value, never the whole document: the window's copy is as old as its last
 * render, and sending it back would undo a change made in the panel, by the
 * toggle chord or by gokeysctl in the meantime (`patchOf` in rules.js). */
async function save(change) {
  const base = view.config;
  const next = JSON.parse(JSON.stringify(base));
  change(next);
  const patch = patchOf(base, next);
  if (!Object.keys(patch).length) return null;
  return invoke("set_config", { patch });
}

/* "Mở hướng dẫn" / "Xem lại hướng dẫn": the settings window shows the setup
 * page at `screen` (`method`, `prefs`, `access`, `ready`, `support`). From the
 * panel this also brings the window forward; the Rust command owns both. */
function openSetup(screen) {
  if (invoke) return invoke("open_setup", { screen: screen || "method" });
  location.href = `setup.html?again=1&screen=${encodeURIComponent(screen || "method")}`;
  return Promise.resolve();
}

/* The tables the window edits, read fresh each time: the daemon and the
 * gokeysctl tool write the same files. */
async function loadMacros() {
  return (await invoke("macros")) ?? [];
}

/* One row's intent, never the whole table: the daemon, the panel or gokeysctl
 * can add a row between a read and a write, and a whole-table write would read
 * the row it never saw as a deletion. Each call answers the table to draw. */
async function saveMacro(row) {
  return (await invoke("set_macro", { row })) ?? [];
}

async function dropMacro(key) {
  return (await invoke("remove_macro", { key })) ?? [];
}

/* The whole table, for an import: the person is replacing the table on purpose. */
async function saveMacros(rows) {
  return (await invoke("set_macros", { rows })) ?? [];
}

/* What smart typing remembers; `null` when no engine answers. */
async function loadLearned() {
  return invoke("learned");
}

async function loadApps() {
  return (await invoke("apps")) ?? [];
}

async function saveApp(row) {
  await invoke("set_app", { row });
  return loadApps();
}

async function removeApp(id) {
  await invoke("remove_app", { id });
  return loadApps();
}

/* `1 giờ 5 phút`, for a daemon that has been up a while. */
function duration(ms) {
  const seconds = Math.floor((ms ?? 0) / 1000);
  if (seconds < 60) return `${seconds} giây`;
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  return hours ? `${hours} giờ ${minutes} phút` : `${minutes} phút`;
}

function millis(value) {
  return `${(value / 1000).toFixed(2)} ms`;
}

/* The names the two shortcuts are known by, in the menu and on the page. */
const HOTKEYS = {
  switch_key_status: "Đổi Việt / Anh",
  convert_hotkey: "Chuyển mã nhanh",
};

const KEYCODES = {
  a: 0, s: 1, d: 2, f: 3, h: 4, g: 5, z: 6, x: 7, c: 8, v: 9, b: 11,
  q: 12, w: 13, e: 14, r: 15, y: 16, t: 17, "1": 18, "2": 19, "3": 20,
  "4": 21, "6": 22, "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28,
  "0": 29, "]": 30, o: 31, u: 32, "[": 33, i: 34, p: 35, "⏎": 36, l: 37,
  j: 38, "'": 39, k: 40, ";": 41, "\\": 42, ",": 43, "/": 44, n: 45,
  m: 46, ".": 47, " ": 49, "`": 50, "⌫": 51, "⎋": 53, "←": 123, "→": 124,
  "↓": 125, "↑": 126,
};
const KEY_LABELS = Object.fromEntries(
  Object.entries(KEYCODES).map(([key, code]) => [code, key.length === 1 ? key.toUpperCase() : key]),
);
const MODIFIER_KEYS = new Set(["Control", "Alt", "Meta", "Shift", "CapsLock"]);

/* `⌃⌥⇧⌘` then the key; the beep has its own checkbox — the same words
 * `gokeys_daemon::hotkey::Chord::label` prints in the menu. */
function chordLabel(packed) {
  const parts = [];
  if (packed & 0x100) parts.push("⌃");
  if (packed & 0x200) parts.push("⌥");
  if (packed & 0x800) parts.push("⇧");
  if (packed & 0x400) parts.push("⌘");
  const key = KEY_LABELS[packed & 0xff];
  if (key !== undefined) parts.push(key === " " ? "Space" : key);
  return parts.join("");
}

/* A stored value as the page shows it; `chưa đặt` for the legacy "no chord". */
function storedChordLabel(packed) {
  // `>>> 0` keeps the masking unsigned: the "no chord" value has its top bit
  // set, which signed bitwise ops would turn negative.
  const bare = ((packed ?? 0) & ~0x8000) >>> 0;
  return bare === 0xfe0000fe || bare === 0 ? "chưa đặt" : chordLabel(packed);
}

/* Which key the event carries. `event.key` is what the layout produces (Option+J
 * is "∆"), so the physical key wins: that is what a shortcut is. */
function keyOfEvent(event) {
  const direct = event.key.toLowerCase();
  if (KEYCODES[direct] !== undefined) return direct;
  const code = event.code ?? "";
  if (code.startsWith("Key")) return code.slice(3).toLowerCase();
  if (code.startsWith("Digit")) return code.slice(5);
  const named = {
    Space: " ", Enter: "⏎", Backspace: "⌫", Escape: "⎋", ArrowLeft: "←",
    ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Comma: ",", Period: ".",
    Slash: "/", Semicolon: ";", Quote: "'", BracketLeft: "[", BracketRight: "]",
    Backslash: "\\", Minus: "-", Equal: "=", Backquote: "`",
  };
  return named[code];
}

/* Pack a keydown. A bare modifier press is shown but not saved: the daemon
 * fires on release and needs its own key. */
function packChord(event) {
  let packed = 0;
  if (event.ctrlKey) packed |= 0x100;
  if (event.altKey) packed |= 0x200;
  if (event.shiftKey) packed |= 0x800;
  if (event.metaKey) packed |= 0x400;
  if (MODIFIER_KEYS.has(event.key)) return { packed, bare: true };
  const key = keyOfEvent(event);
  const code = key === undefined ? undefined : KEYCODES[key];
  if (code === undefined) return { packed, bare: true };
  return { packed: packed | code, bare: false };
}

/* A chord with the stored beep bit kept: the new page records the keys only,
 * and a person who turned the beep on keeps it. */
function withBeep(stored, packed) {
  return ((packed & ~0x8000) | ((stored ?? 0) & 0x8000)) >>> 0;
}

/* ---- the shortcut recorder ---------------------------------------------- */
/* One implementation, both pages. A chord needs ⌃, ⌥ or ⌘: ⇧T alone is a
 * capital T, and a bare letter types in whatever app has the keyboard, so both
 * are refused and recording stays on. Two modifiers pressed and released with
 * no key between are the ⌃⇧ toggle Unikey and OpenKey people use — that is the
 * 0xFE key byte plus the modifier bits. `event.code` decides the key (⌥Z is
 * "Ω" in `event.key`), a repeat is not a chord, Esc cancels and Backspace
 * clears. */
const RECORD_REFUSED = "Cần giữ ⌃, ⌥ hoặc ⌘ cùng phím này";
const RECORD_HINT = "Esc để thôi, ⌫ để xoá phím.";
const RECORD_MODIFIER_BITS = { Control: 0x100, Alt: 0x200, Shift: 0x800, Meta: 0x400 };
const RECORD_SIGNS = [
  [0x100, "⌃"],
  [0x200, "⌥"],
  [0x800, "⇧"],
  [0x400, "⌘"],
];
const RECORD_MAJOR = 0x100 | 0x200 | 0x400;
/* The key byte of a chord that is only modifiers. */
const RECORD_MODIFIERS_ONLY = 0xfe;
const RECORD_LIMIT_MS = 15000;

const RECORD_CODES = {
  Space: " ",
  Enter: "⏎",
  Backspace: "⌫",
  Escape: "⎋",
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Semicolon: ";",
  Quote: "'",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Minus: "-",
  Equal: "=",
  Backquote: "`",
};

/* The physical key a chord names; never `event.key`, which the layout rewrites. */
function keyOfCode(code) {
  if (!code) return undefined;
  if (code.startsWith("Key")) return code.slice(3).toLowerCase();
  if (code.startsWith("Digit")) return code.slice(5);
  return RECORD_CODES[code];
}

function modifierBitsOf(event) {
  let bits = 0;
  if (event.ctrlKey) bits |= 0x100;
  if (event.altKey) bits |= 0x200;
  if (event.shiftKey) bits |= 0x800;
  if (event.metaKey) bits |= 0x400;
  return bits;
}

function modifierSigns(bits) {
  return RECORD_SIGNS.filter(([bit]) => bits & bit)
    .map(([, sign]) => sign)
    .join("");
}

/* `handlers`: onChange() while recording, onSave(packed), onClear(), onRefuse(text),
 * onHold(true/false) — the daemon must let the keys through while recording.
 * The hold is released on every end, including a 15 s timeout of our own. */
function createRecorder(handlers) {
  let field = null;
  let held = 0;
  // Every modifier pressed during this recording: ⌃ then ⇧ then let go is one
  // chord, and each keyup alone would count only itself.
  let seen = 0;
  let typed = false;
  let timer = 0;
  const end = () => {
    const was = field !== null;
    field = null;
    held = 0;
    seen = 0;
    typed = false;
    clearTimeout(timer);
    if (was) handlers.onHold?.(false);
  };
  const api = {
    get field() {
      return field;
    },
    get active() {
      return field !== null;
    },
    /* What the button says while it listens. */
    get label() {
      return held ? `${modifierSigns(held)}…` : "Nhấn phím mới";
    },
    /* The line beside the button while recording. */
    get note() {
      return field === null ? "" : `${this.label} · ${RECORD_HINT}`;
    },
    start(next) {
      end();
      field = next;
      held = 0;
      typed = false;
      handlers.onHold?.(true);
      handlers.onChange?.();
      // The daemon expires its own hold after 15 s; the page lets go with it.
      timer = setTimeout(() => {
        if (field !== null) api.cancel();
      }, RECORD_LIMIT_MS);
    },
    cancel() {
      if (field === null) return;
      end();
      handlers.onChange?.();
    },
    keydown(event) {
      if (field === null) return false;
      event.preventDefault();
      if (event.repeat) return true;
      const bits = modifierBitsOf(event);
      if (event.code === "Escape") {
        api.cancel();
        return true;
      }
      if (event.code === "Backspace" && (bits & RECORD_MAJOR) === 0) {
        const which = field;
        end();
        handlers.onClear?.(which);
        handlers.onChange?.();
        return true;
      }
      if (event.key in RECORD_MODIFIER_BITS) {
        held |= RECORD_MODIFIER_BITS[event.key];
        seen |= RECORD_MODIFIER_BITS[event.key];
        typed = false;
        handlers.onChange?.();
        return true;
      }
      typed = true;
      const key = keyOfCode(event.code);
      if (key === undefined || (bits & RECORD_MAJOR) === 0) {
        // The refusal is drawn by the page itself; a repaint here would put the
        // live label back over the sentence.
        handlers.onRefuse?.(RECORD_REFUSED);
        return true;
      }
      const packed = (bits | KEYCODES[key]) >>> 0;
      const which = field;
      end();
      handlers.onSave?.(packed, which);
      handlers.onChange?.();
      return true;
    },
    keyup(event) {
      if (field === null) return false;
      if (!(event.key in RECORD_MODIFIER_BITS)) return false;
      event.preventDefault();
      const bit = RECORD_MODIFIER_BITS[event.key];
      held &= ~bit;
      if (typed || held !== 0) {
        handlers.onChange?.();
        return true;
      }
      // Everything is up and no key was pressed: two or more modifiers held
      // together are the chord (⌃⇧), one on its own is not.
      const released = seen | bit;
      const modifiers = [0x100, 0x200, 0x800, 0x400].filter((each) => released & each).length;
      if (modifiers < 2) {
        handlers.onRefuse?.(RECORD_REFUSED);
        return true;
      }
      const packed = (RECORD_MODIFIERS_ONLY | released) >>> 0;
      const which = field;
      end();
      handlers.onSave?.(packed, which);
      handlers.onChange?.();
      return true;
    },
    /* A click elsewhere or the window losing focus ends recording. */
    blur() {
      if (field !== null) api.cancel();
    },
  };
  return api;
}
