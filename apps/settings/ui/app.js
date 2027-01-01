/* The window: the setup as Vietnamese sentences on one page.
 *
 * Every word comes from `copy.js` (`T`), every choice is our own listbox
 * (`controls.js`, `Menu`), and every explanation is our own tip (`data-tip`), so
 * nothing here is the webview's native control. Everything on screen comes from
 * one `view` (Rust renders it), plus the two tables the window edits. A change
 * is written as the smallest patch onto the newest config; a render that
 * arrives while a control has focus, a list is open or text is typed paints
 * around them, never over them. */

let view = null; // the last render from Rust
let macros = []; // the shortcut table as last read or saved
let apps = []; // the per-app table as last read or saved
let appChoices = []; // the installed bundles "Thêm ứng dụng" offers
let learned = null; // the words smart typing remembers; null without an engine
let macrosAll = false; // whether the whole shortcut table is shown
let converted = ""; // the last conversion, for "Sao chép kết quả"
let routed = null; // the last page Rust asked the window to open
let activePage = "main"; // the sidebar page on screen
const WINDOW_PAGES = ["main", "tat", "app", "phim", "ma", "may"];
/* A slug from `--page`, the menu, or the old pages, mapped to the page that now
 * holds it: every existing shortcut still goes where it says. */
const PAGE_ROUTE = {
  "": "main",
  "tong-quan": "main",
  "phim-tat": "phim",
  "go-tat": "tat",
  "chuyen-ma": "ma",
  "ung-dung": "app",
  "gioi-thieu": "may",
};
let popApp = null; // the app whose popover is open, by id

const $ = (selector, node = document) => node.querySelector(selector);
const $$ = (selector, node = document) => [...node.querySelectorAll(selector)];
const esc = (text) =>
  String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/* ---- the shortcut recorder, shared with the panel ------------------------ */
const recorder = createRecorder({
  onHold: (hold) => invoke?.("hold_hotkeys", { hold })?.catch((error) => report(`hold_hotkeys: ${error}`)),
  onChange: () => paintChords(),
  onRefuse: (text) => recNote(text),
  onSave: (packed, field) => {
    if (field) persistField(field, withBeep(view?.config?.[field], packed));
  },
  onClear: (field) => {
    // ⌫ clears the keys, not the sound: the beep is the person's other choice
    // and lives in the same value (`withBeep` keeps it for a recording).
    if (field) persistField(field, withBeep(view?.config?.[field], UNSET_CHORD));
  },
});

let recMessage = "";
let recTimer = 0;

/* The one line under the shortcut rows: what is being heard, or why the keys
 * were refused. A refusal is the louder line. */
function recNote(text) {
  recMessage = text;
  paintChords();
  clearTimeout(recTimer);
  recTimer = setTimeout(() => {
    recMessage = "";
    paintChords();
  }, 4000);
}

/* ---- the footer ---------------------------------------------------------- */
let hintTimer = 0;

/* The footer's one line, only while it says something: a save result or an
 * error. It clears itself, and an empty line takes no space. */
function say(text) {
  $("#hint").textContent = text;
  clearTimeout(hintTimer);
  hintTimer = setTimeout(() => ($("#hint").textContent = ""), 6000);
}

function report(message) {
  try {
    invoke?.("log", { message });
  } catch {
    /* nothing to report to: the window says it itself */
  }
}

/* A failure the person reads: one sentence from the sheet; the raw text goes to
 * the terminal. */
function fail(what, error) {
  report(`${what}: ${error}`);
  say(T.footer.failed(what));
}

/* The language pair is a plain choice: one field, no popup. */
document.addEventListener("click", (event) => {
  const choice = event.target.closest?.('[data-choice="language"]');
  if (choice && view) persistField("language", choice.dataset.value);
});

/* The pair is a radio group: arrow keys move the choice and the focus, Home
 * and End jump to the ends, as a native radio group does. */
$("#lang").addEventListener("keydown", (event) => {
  const buttons = $$("[data-choice=language]");
  const target = radioTarget(event, buttons);
  if (!target) return;
  for (const button of buttons) {
    button.setAttribute("aria-checked", button === target ? "true" : "false");
    button.tabIndex = button === target ? 0 : -1;
  }
  $("#lang").classList.toggle("en", target.dataset.value !== "vietnamese");
  target.focus();
  if (view) {
    // A refused save keeps the stored choice marked, as the click path does:
    // the pair is repainted from the view once the answer is in.
    persistField("language", target.dataset.value).then(paintLanguage);
  }
});

/* ---- saving -------------------------------------------------------------- */
/* One field, written as one field. `render` adopts the answer, so the window
 * and the daemon never disagree about what is stored. */
async function persistField(field, value) {
  try {
    const next = await save((config) => {
      const path = field.split(".");
      let target = config;
      for (const key of path.slice(0, -1)) target = target[key];
      target[path[path.length - 1]] = value;
    });
    if (next) render(next);
  } catch (error) {
    fail("Lưu cài đặt", error);
  }
}

async function persist(change) {
  try {
    const next = await save(change);
    if (next) render(next);
  } catch (error) {
    fail("Lưu cài đặt", error);
  }
}

/* ---- the static parts of the page --------------------------------------- */
/* Labels, headings and the tick rows are built once: a repaint only changes
 * what a render can change (a checked box, a chosen word). */
function buildPage() {
  document.title = "goKeys";
  document.documentElement.lang = "vi";

  for (const page of WINDOW_PAGES) $(`#nav-label-${page}`).textContent = T.pages[page];
  for (const nav of $$("[data-nav]")) {
    nav.addEventListener("click", () => showPage(nav.dataset.nav, true));
  }
  showPage("main");
  $("#h-thu").textContent = T.tryHeading;
  $("#adv-label").textContent = T.advancedHeading;
  $("#h-phim").textContent = T.h_phim;
  $("#h-app").textContent = T.h_app;
  $("#h-sua").textContent = T.h_sua;
  $("#h-tat").textContent = T.h_tat;
  $("#h-ma").textContent = T.convert.title;
  $("#h-may").textContent = T.h_may;

  $("#learned-clear").textContent = T.learned.clear;
  $("#learned-clear").setAttribute("data-tip", T.learned.clearTip);
  $("#learned-show").setAttribute("data-tip", T.learned.showTip);
  const find = $("#learned-find");
  find.setAttribute("aria-label", T.learned.find);
  find.setAttribute("placeholder", T.learned.find);
  find.setAttribute("data-tip", T.learned.find);
  const tryInput = $("#try");
  tryInput.setAttribute("data-tip", T.tryTip);
  tryInput.setAttribute("aria-label", T.tryHeading);

  $("#g-khi").innerHTML = T.khi.map(tick).join("");
  $("#g-adv").innerHTML = [...T.advanced, ...T.nhanh].map(tick).join("");
  $("#g-app").innerHTML = T.app.map(tick).join("");
  $("#g-sua").innerHTML = T.sua.map(tick).join("");
  $("#g-conv").innerHTML = tick(T.convert.removeMarks);
  $("#g-macro").innerHTML = T.macroToggles.map(tick).join("");
  $("#g-hold").innerHTML = T.hold.map(tick).join("");
  // Not a field of its own: the sound is one bit of the switch shortcut.
  $("#g-beep").innerHTML = `<label class="ph" data-tip="${esc(T.beep[2])}"><input type="checkbox" id="beep">${esc(T.beep[1])}</label>`;
  $("#g-sys").innerHTML = T.system
    .filter(([, , , platform]) => !platform || platform === "mac")
    .map(tick)
    .join("");

  // The two shortcut rows: a label on the left, the key on the right.
  $("#l-switch").textContent = T.hotkey.switch_key_status;
  $("#l-convert").textContent = T.hotkey.convert_hotkey;
  $("#hk-toggle").setAttribute("data-tip", T.phim[0][1]);
  $("#hk-convert").setAttribute("data-tip", T.phim[1][1]);
  $("#conflict-clear").textContent = T.clash.clear;

  // The macro form.
  const key = $("#m-key");
  const value = $("#m-value");
  key.setAttribute("aria-label", T.macro.keyField);
  key.setAttribute("placeholder", "hn");
  key.setAttribute("data-tip", "Ví dụ: hn");
  value.setAttribute("aria-label", T.macro.valueField);
  value.setAttribute("placeholder", "Hà Nội");
  value.setAttribute("data-tip", "Ví dụ: Hà Nội");
  const add = $("#m-add");
  add.textContent = T.macro.add;
  add.setAttribute("data-tip", "Thêm một từ gõ tắt");

  // The converter's three choices, one row each.
  $("#conv-title").innerHTML = [
    ["from", T.convert.fromLabel],
    ["to", T.convert.toLabel],
    ["case", T.convert.caseLabel],
  ]
    .map(
      ([key, label]) =>
        `<div class="row"><span class="name">${esc(label)}</span><button class="pick" id="pick-c${key}" type="button"></button></div>`,
    )
    .join("");
  $("#pick-cfrom").setAttribute("data-tip", T.convert.tip);
  const run = $("#clipboard-convert");
  run.textContent = T.convert.run;
  run.setAttribute("data-tip", T.convert.tip);
  const preview = $("#xem");
  $("#xem-sum").textContent = T.convert.preview;
  preview.querySelector("#conv-source").setAttribute("placeholder", T.convert.source);
  preview.querySelector("#conv-source").setAttribute("aria-label", T.convert.source);
  preview.querySelector("#conv-source").setAttribute("data-tip", T.convert.source);
  preview.querySelector("#conv-result").setAttribute("placeholder", T.convert.result);
  preview.querySelector("#conv-result").setAttribute("aria-label", T.convert.result);
  $("#conv-copy").textContent = T.convert.copy;
  $("#conv-copy").setAttribute("data-tip", "Chép kết quả vào bộ nhớ tạm");
  $("#conv-save").textContent = T.convert.save;
  $("#conv-save").setAttribute("data-tip", "Ghi kết quả ra một tệp");

  // Hệ thống.
  $("#xem-sum").setAttribute("data-tip", T.convert.preview);
  $("#tt-label").textContent = T.technical.summary;
  $("#reset-label").textContent = T.reset.label;
  $("#reset").setAttribute("data-tip", T.reset.detail);
  $("#repo-label").textContent = T.repo;
  $("#repo").setAttribute("data-tip", "Mở trang goKeys trên GitHub");
  $("#guide-label").textContent = T.guide.review;
  $("#guide").setAttribute("data-tip", "Mở lại các bước thiết lập ban đầu");
  $("#reset-permission-label").textContent = T.notice.permission.again;
  $("#perm-fix-label").textContent = T.permissionFix;
  $("#perm-access-label").textContent = platWords().accessibility;
  $("#support-label").textContent = T.setup.pages[4].title;
  $("#support").setAttribute("data-tip", T.guide.supportTip);
  $("#tt-list").innerHTML = [
    ["keys", T.technical.keys],
    ["latency", T.technical.latency],
    ["dropped", T.technical.dropped],
    ["uptime", T.technical.uptime],
    ["lastError", T.technical.lastError],
  ]
    .map(([id, label]) => `<dt>${esc(label)}</dt><dd id="stat-${id === "lastError" ? "error" : id}">—</dd>`)
    .join("");

  // The shortcut table's own words.
  paintMacroForm();
}

/* One page at a time: the sidebar names the six, and the heading follows. */
function showPage(id, focus = false) {
  if (!WINDOW_PAGES.includes(id)) id = "main";
  const changed = activePage !== id;
  activePage = id;
  // A recording belongs to the page that started it: leaving Phím tắt must
  // release the hold, not keep swallowing keys on the page now shown.
  if (changed && recorder.active) recorder.blur();
  for (const page of $$("[data-view]")) page.hidden = page.dataset.view !== id;
  for (const nav of $$("[data-nav]")) {
    if (nav.dataset.nav === id) nav.setAttribute("aria-current", "page");
    else nav.removeAttribute("aria-current");
  }
  $("#page-title").textContent = T.pages[id];
  if (changed) $("#b").scrollTop = 0;
  if (view) paintNotice();
  if (focus) $("#page-title").focus();
}

/* One tick row: a checkbox and its label, with the sheet's explanation as the
 * tooltip. */
function tick([field, label, tip, platform]) {
  const id = field;
  return `<label class="ph" data-tip="${esc(tip || label)}"><input type="checkbox" data-field="${esc(id)}"${
    platform ? ` data-platform="${esc(platform)}"` : ""
  }>${esc(label)}</label>`;
}

/* The typing test's placeholder follows the method, as the sheet writes it. */
function paintTryPlaceholder() {
  const vni = view?.config?.method === "vni";
  $("#try").setAttribute("placeholder", vni ? T.tryPlaceholder.vni : T.tryPlaceholder.telex);
}

function paintMacroForm() {
  $("#m-key").setAttribute("placeholder", "hn");
  $("#m-value").setAttribute("placeholder", "Hà Nội");
}

/* ---- the three dropdown rows and the language pair ---------------------- */
const PICKERS = {
  method: () => ({
    id: "pick-method",
    label: "Kiểu gõ",
    options: T.method.map(([value, label, detail]) => ({ value, label, detail })),
    value: view.config.method,
    onChange: (value) => persistField("method", value),
  }),
  encoding: () => ({
    id: "pick-encoding",
    label: "Bảng mã",
    options: T.encoding.map(([value, label, detail]) => ({ value, label, detail })),
    value: view.config.encoding,
    onChange: (value) => persistField("encoding", value),
  }),
  tone: () => ({
    id: "pick-tone",
    label: "Đặt dấu",
    options: T.tone.map(([value, label, detail]) => ({ value, label, detail })),
    value: view.config.modern_orthography ? "modern" : "old",
    onChange: (value) => persistField("modern_orthography", value === "modern"),
  }),
};

function paintSentence() {
  $("#l-lang").textContent = "Ngôn ngữ";
  $("#l-method").textContent = PICKERS.method().label;
  $("#l-encoding").textContent = PICKERS.encoding().label;
  $("#l-tone").textContent = PICKERS.tone().label;
  for (const pick of Object.values(PICKERS)) {
    const config = pick();
    const chosen = config.options.find((option) => option.value === config.value);
    $(`#${config.id}`).setAttribute("data-tip", chosen?.detail || config.label);
    Menu.set($(`#${config.id}`), {
      label: config.label,
      options: config.options,
      value: config.value,
      text: config.text,
      onChange: config.onChange,
    });
  }
}

/* The language pair is the reference's segmented control: the chosen word is
 * painted from the config, and the slider follows it. */
function paintLanguage() {
  const value = view.config.language;
  for (const button of $$("[data-choice=language]")) {
    const chosen = button.dataset.value === value;
    button.setAttribute("aria-checked", chosen ? "true" : "false");
    button.tabIndex = chosen ? 0 : -1;
  }
  $("#lang").classList.toggle("en", value !== "vietnamese");
}

/* ---- the converter's three choices ------------------------------------- */
function paintConverter() {
  const convert = view.config.convert;
  const encodingOptions = T.encoding.map(([value, label, detail]) => ({ value, label, detail }));
  for (const [id, label, value, key] of [
    ["pick-cfrom", T.convert.from, convert.from, "from"],
    ["pick-cto", T.convert.to, convert.to, "to"],
  ]) {
    Menu.set($(`#${id}`), {
      label: "Bảng mã",
      options: encodingOptions,
      value,
      onChange: (next) => persistField(`convert.${key}`, next),
    });
  }
  Menu.set($("#pick-ccase"), {
    label: T.convert.case,
    options: T.convert.cases.map(([value, text]) => ({ value, label: text })),
    value: convert.case,
    onChange: (next) => persistField("convert.case", next),
  });
  paintConvertAction();
}

/* Converting to the charset a text is already in changes no character: the
 * action says why and is turned off, instead of a success line about nothing. */
function nothingToConvert() {
  const convert = view.config.convert;
  return convert.from === convert.to && convert.case === "none" && !convert.remove_marks;
}

function paintConvertAction() {
  const button = $("#clipboard-convert");
  const idle = nothingToConvert();
  button.disabled = idle;
  button.dataset.tip = idle ? T.convert.sameCharset : T.convert.tip;
}

/* ---- rendering ----------------------------------------------------------- */
function render(next) {
  if (next) view = next;
  if (!view) return;
  paintSentence();
  paintLanguage();
  paintSwitches();
  paintConverter();
  paintTryPlaceholder();
  paintNotice();
  paintFooter();
  paintEngine();
  paintChords();
  paintMacros();
  paintLearned();
  paintApps();
  paintRoute();
}

function paintRoute() {
  if (!view || typeof view.page !== "string") return;
  // A request number, not the page name: the menu asking for the page that is
  // already up is still a request (it may have been left since), and the draft
  // compares the same number to let a newer request win after the guide.
  const request = typeof view.page_request === "number" ? view.page_request : view.page;
  // The toolbar asks for the new page ids (`--page phim`), the old slugs still
  // answer, and anything else opens the first page rather than nothing.
  const target = PAGE_ROUTE[view.page] ?? (WINDOW_PAGES.includes(view.page) ? view.page : "main");
  // An answered request stays answered: every live update repeats it, and must
  // not take the person off the page they chose since.
  if (request === routed) return;
  routed = request;
  showPage(target);
}

function paintSwitches() {
  // Every box is drawn from the stored value, focused or not: a control that
  // kept a stale value would send a change nobody made (`verifier #302` item 5).
  for (const box of $$("input[data-field]")) {
    const value = Boolean(readField(view.config, box.dataset.field));
    if (box.checked !== value) box.checked = value;
  }
  $("[data-field=learn_typing]").disabled = !view.config.smart_typing;
  const beep = $("#beep");
  const on = Boolean((view.config.switch_key_status ?? 0) & 0x8000);
  if (beep && beep.checked !== on) beep.checked = on;
}

/* The sidebar's one status word follows the same source as the notice above the
 * page: a missing grant is not "Đang hoạt động", and the colour follows it. */
function paintFooter() {
  const daemon = view.daemon;
  const status = $("#st");
  const words = T.footer.status;
  const noGrant = ["missing", "partial", "stale-entry", "revoked-while-running"].includes(
    daemon.permission,
  );
  if (!daemon.connected) {
    status.textContent = words.off;
    status.className = "bad";
  } else if (daemon.paused_by_engine || daemon.paused_by) {
    status.textContent = words.paused;
    status.className = "bad";
  } else if (noGrant) {
    /* Accessibility is granted and an old Giám sát đầu vào entry is what stops
     * the letters, so the sidebar names the removal, never "chưa có quyền". */
    status.textContent = daemon.permission === "partial" ? words.oldEntry : words.noPermission;
    status.className = "bad";
  } else if (daemon.health === "healthy") {
    status.textContent = words.healthy;
    status.className = "";
  } else {
    status.textContent = daemon.reason;
    status.className = "bad";
  }
}

function openGuideAtAccess() {
  openSetup("access");
}

/* The one notice above the sentence: the most serious state still true, with
 * its one fixing button. The order follows what stops typing, worst first. */
function noticeOf() {
  const daemon = view.daemon;
  const config = view.config;
  const permission = daemon.permission;
  if (view.notice) {
    const notice = T.notice.corrupt(view.notice_path || "");
    return { title: notice.title, detail: view.notice, icon: true };
  }
  if (daemon.connected && permission === "missing") {
    const n = T.notice.permission;
    return {
      kind: "permission",
      title: n.title,
      detail: n.detail,
      go: [T.guide.open, openGuideAtAccess],
      icon: true,
    };
  }
  if (daemon.connected && permission === "partial") {
    const n = T.notice.partial;
    return { kind: "permission", title: n.title, detail: n.detail, go: [T.guide.open, openGuideAtAccess] };
  }
  if (daemon.connected && permission === "stale-entry") {
    const n = T.notice.stale;
    return {
      kind: "permission",
      title: n.title,
      detail: n.detail,
      go: [T.guide.open, openGuideAtAccess],
      icon: true,
    };
  }
  if (daemon.connected && permission === "revoked-while-running") {
    const n = T.notice.revoked;
    return { kind: "permission", title: n.title, detail: n.detail, go: [T.guide.open, openGuideAtAccess] };
  }
  if (!daemon.connected) {
    const n = daemon.retry ? T.notice.offlineFailed : T.notice.offline;
    return {
      title: n.title,
      detail: daemon.retry ? daemon.reason : T.notice.offline.detail,
      go: [n.go, () => retryDaemon()],
    };
  }
  if (daemon.paused_by_engine) {
    const n = T.notice.engine(daemon.paused_by_engine);
    return { title: n.title, detail: n.detail, go: [n.go, () => quitPredecessor(daemon.paused_by_engine)] };
  }
  if (daemon.paused_by) {
    const n = T.notice.paused(daemon.paused_by);
    return { title: n.title, detail: n.detail };
  }
  if (config.encoding !== "unicode") {
    const n = T.notice.charset(label(T.encoding, config.encoding));
    return { title: n.title, detail: n.detail, go: [n.go, () => persist((config) => (config.encoding = "unicode"))] };
  }
  if (daemon.last_error) {
    return { title: T.technical.lastError, detail: daemon.last_error };
  }
  return null;
}

function paintNotice() {
  const notice = noticeOf();
  const box = $("#note");
  // The permission page names the missing grants and carries their own button,
  // so the same notice would be a second main action on that page — except for
  // the removal state: its one row says "đã cấp", which is true, and the old
  // entry in Giám sát đầu vào has no row to live on. There the notice is the
  // only place that can say what to do.
  const onPermissionPage =
    notice?.kind === "permission" && activePage === "may" && view?.daemon?.permission !== "partial";
  box.hidden = !notice || onPermissionPage;
  if (!notice || onPermissionPage) return;
  $("#note-title").textContent = notice.title;
  $("#note-detail").textContent = notice.detail;
  $("#note-icon").hidden = !notice.icon;
  const go = $("#note-go");
  go.hidden = !notice.go;
  if (notice.go) {
    go.textContent = notice.go[0];
    go.onclick = notice.go[1];
  }
  const link = $("#note-link");
  link.hidden = !notice.link;
  if (notice.link) {
    link.textContent = notice.link[0];
    link.onclick = notice.link[1];
  }
}

/* The engine numbers, from the daemon's own snapshot; nothing is invented when
 * it does not answer. */
function paintEngine() {
  const daemon = view.daemon;
  const said = T.technical;
  $("#stat-keys").textContent = daemon.connected ? String(daemon.keys_seen) : "—";
  $("#stat-latency").textContent = daemon.connected ? millis(daemon.last_latency_us) : "—";
  $("#stat-dropped").textContent = daemon.connected ? String(daemon.dropped) : "—";
  $("#stat-uptime").textContent = daemon.connected ? duration(daemon.uptime_ms) : "—";
  $("#stat-error").textContent = daemon.connected
    ? daemon.last_error
      ? "có lỗi"
      : said.none
    : "—";
  const words = T.permissionWord;
  const permission = daemon.permission;
  const unknown = !daemon.connected || permission === "unknown";
  // One row: the only grant goKeys needs is Accessibility. A partial grant is
  // Accessibility on with an old goKeys entry still in Giám sát đầu vào, and
  // that row belongs to the permission notice, not to a permission goKeys uses.
  const accessibility = unknown
    ? words.unknown
    : permission === "granted" || permission === "partial"
      ? words.granted
      : words.missing;
  $("#perm-access").textContent = accessibility;
  // The removal state has no button here: the notice's "Mở hướng dẫn" opens the
  // same pane, and "Xoá mục cũ" would read as goKeys deleting the entry itself.
  $("#perm-fix-row").hidden = unknown || permission === "granted" || permission === "partial";
  $("#version").textContent = T.version(view.version);
}

/* ---- the shortcut chords ------------------------------------------------- */
function chordText(field) {
  if (recorder.active && recorder.field === field) return recorder.label;
  const stored = storedChordLabel(view?.config?.[field]);
  return stored === "chưa đặt" ? T.record.unset : stored;
}

function paintChords() {
  for (const [field, id] of [
    ["switch_key_status", "#hk-toggle"],
    ["convert_hotkey", "#hk-convert"],
  ]) {
    const button = $(id);
    const rec = recorder.active && recorder.field === field;
    const text = chordText(field);
    button.textContent = text;
    button.classList.toggle("rec", rec);
    button.classList.toggle("none", text === T.record.unset && !rec);
    button.setAttribute("aria-label", `${T.hotkey[field]}: ${rec ? T.record.recording : text}`);
  }
  const hint = $("#rec-hint");
  const said = recMessage || (recorder.active ? `${T.record.recording} ${T.record.hint}` : "");
  hint.hidden = !said;
  hint.textContent = said;
  const conflict = $("#conflict");
  const clash = hotkeyClash(view?.config);
  conflict.hidden = !clash;
  if (clash) $("#conflict-text").textContent = T.clash.text;
}

document.addEventListener("keydown", (event) => {
  if (recorder.keydown(event)) event.stopPropagation();
});
document.addEventListener("keyup", (event) => {
  if (recorder.keyup(event)) event.stopPropagation();
});
// A click elsewhere, or the window losing focus, ends recording.
document.addEventListener(
  "pointerdown",
  (event) => {
    if (recorder.active && !event.target.closest?.("[data-hk], #rec-hint")) recorder.blur();
  },
  true,
);
window.addEventListener("blur", () => recorder.blur());

/* ---- the shortcut table -------------------------------------------------- */
function macroRow(entry) {
  // The tick is a direct child of the row's own grid: wrapped in a label it sat
  // a few pixels above the text it belongs to.
  return `<li class="m${entry.enabled ? "" : " off"}" data-macro="${esc(entry.key)}">
<input type="checkbox" data-en="1" aria-label="${esc(T.macro.keyField)}: ${esc(entry.key)}" data-tip="${
    entry.enabled ? "Đang dùng từ gõ tắt này" : "Từ gõ tắt này đang tắt"
  }"${entry.enabled ? " checked" : ""}>
<input class="k" data-m="0" value="${esc(entry.key)}" aria-label="${esc(T.macro.keyField)}" spellcheck="false" data-tip="${esc(
    T.macro.keyField,
  )}">
<input class="v" data-m="1" value="${esc(entry.value)}" aria-label="${esc(T.macro.valueField)}" spellcheck="false" data-tip="${esc(
    T.macro.valueField,
  )}">
<button class="x" data-del="1" aria-label="Xóa ${esc(entry.key)}" data-tip="Xóa từ gõ tắt">${CROSS}</button></li>`;
}

/* The stored row a control belongs to, by the key its list item was drawn
 * with. An index would point into a table that a rename has already reordered
 * (`verifier #314`). */
function rowOf(node) {
  const key = node.closest("li")?.dataset.macro;
  return key === undefined ? null : macros.find((entry) => entry.key === key) ?? null;
}

/* The cell the person is typing in, if its text is not stored yet: a poll that
 * rebuilt the list under them would put back the old text mid-word. */
function macroBeingEdited(list) {
  const active = document.activeElement;
  if (!active || !list.contains(active) || active.dataset.m === undefined) return null;
  const row = rowOf(active);
  if (!row) return null;
  const stored = active.dataset.m === "0" ? row.key : row.value;
  return active.value !== stored ? active : null;
}

function paintMacros() {
  const list = $("#macros");
  if (macroBeingEdited(list)) return;
  const active = document.activeElement;
  const focus = active && list.contains(active) ? {
    row: active.closest("li")?.dataset.macro ?? null,
    field: active.dataset.m ?? active.dataset.en ?? active.tagName.toLowerCase(),
  } : null;
  const shown = macrosAll ? macros : macros.slice(0, 8);
  list.innerHTML = shown.length ? shown.map(macroRow).join("") : `<li class="empty">${esc(T.macro.empty)}</li>`;
  if (focus?.row) {
    const row = [...list.querySelectorAll("li")].find((item) => item.dataset.macro === focus.row);
    [...(row?.querySelectorAll("input,button") ?? [])]
      .find((node) => (node.dataset.m ?? node.dataset.en ?? node.tagName.toLowerCase()) === focus.field)
      ?.focus();
  }
  const links = [];
  if (macros.length > 8) {
    links.push(
      `<button class="link" type="button" id="macros-all" data-tip="${
        macrosAll ? "Chỉ hiện vài từ đầu" : "Hiện cả bảng"
      }">${macrosAll ? T.macro.collapse : T.macro.all(macros.length)}</button>`,
    );
  }
  links.push(`<button class="link" type="button" id="macro-import" data-tip="Thêm từ gõ tắt từ một tệp">${T.macro.import}</button>`);
  if (macros.length) {
    links.push(
      `<button class="link" type="button" id="macro-export" data-tip="Ghi bảng gõ tắt ra một tệp">${T.macro.export}</button>`,
    );
  }
  $("#mlinks").innerHTML = links.join("");
}

async function refreshMacros() {
  try {
    const rows = await loadMacros();
    const signature = JSON.stringify(rows);
    if (signature === macrosSignature) return;
    macros = rows;
    macrosSignature = signature;
    paintMacros();
  } catch (error) {
    report(`macros: ${error}`);
  }
}

let macrosSignature = "";

async function writeMacro(row) {
  try {
    macros = await saveMacro(row);
    macrosSignature = JSON.stringify(macros);
    paintMacros();
    say(T.macro.saved);
    return true;
  } catch (error) {
    // The control shows what was typed; the table says what is stored. Leave
    // the cell first, or the guard above would keep the refused text on screen.
    document.activeElement?.blur();
    fail("Lưu từ gõ tắt", error);
    paintMacros();
    return false;
  }
}

/* ---- what smart typing remembers ----------------------------------------- */
const LEARNED_SHOWN = 100;
/* `te` finds `tét` and `thế`: nobody types the marks to look a word up. */
function bare(text) {
  return text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/đ/g, "d");
}

function paintLearned() {
  const row = $("#learned-row");
  const box = $("#learned-view");
  const words = learned?.words ?? [];
  const some = words.length > 0;
  // A file nobody could read may still hold words: it can be deleted too.
  const left = some || learned?.unreadable;
  // With the switch off, what was kept can still be seen and deleted.
  row.hidden = !learned || !(left || (view.config.smart_typing && view.config.learn_typing));
  const open = some && $("#learned-show").getAttribute("aria-expanded") === "true";
  $("#learned-count").textContent = some
    ? T.learned.count(words.length)
    : left ? T.learned.unreadable : T.learned.none;
  $("#learned-show").hidden = !some;
  $("#learned-clear").hidden = !left;
  $("#learned-show").textContent = open ? T.learned.hide : T.learned.show;
  $("#learned-show").setAttribute("aria-expanded", String(Boolean(open)));
  box.hidden = row.hidden || !open;
  if (box.hidden) return;

  const list = $("#learned");
  const focused = list.contains(document.activeElement)
    ? document.activeElement.closest("li")?.dataset.word
    : undefined;
  const wanted = bare($("#learned-find").value.trim());
  const found = words.filter((word) =>
    [word.text, ...word.after].some((each) => bare(each).includes(wanted)),
  );
  const rows = found.slice(0, LEARNED_SHOWN).map(
    ({ text, times, after }) =>
      `<li data-word="${esc(text)}"><b>${esc(text)}</b><span>${esc(
        [T.learned.times(times), ...(after.length ? [T.learned.after(after)] : [])].join(" · "),
      )}</span><button class="x" type="button" aria-label="${esc(
        T.learned.forget(text),
      )}" data-tip="${esc(T.learned.forgetTip)}">${CROSS}</button></li>`,
  );
  if (!found.length) rows.push(`<li class="empty">${esc(T.learned.notFound)}</li>`);
  if (found.length > LEARNED_SHOWN) {
    rows.push(`<li class="empty">${esc(T.learned.more(found.length - LEARNED_SHOWN))}</li>`);
  }
  const html = rows.join("");
  if (html === learnedPaintKey) return;
  learnedPaintKey = html;
  list.innerHTML = html;
  if (focused !== undefined) focusLearned(focused);
}

let learnedPaintKey = "";

function focusLearned(word) {
  [...$$("#learned li")].find((row) => row.dataset.word === word)?.querySelector("button")?.focus();
}

async function refreshLearned() {
  try {
    learned = await loadLearned();
  } catch (error) {
    learned = null;
    report(`learned: ${error}`);
  }
  paintLearned();
}

$("#learned-show").addEventListener("click", (event) => {
  const open = event.currentTarget.getAttribute("aria-expanded") === "true";
  event.currentTarget.setAttribute("aria-expanded", String(!open));
  $("#learned-find").value = "";
  paintLearned();
});
$("#learned-find").addEventListener("input", paintLearned);
$("#learned").addEventListener("click", async (event) => {
  const row = event.target.closest("button")?.closest("li");
  if (!row) return;
  const text = row.dataset.word;
  // The keyboard goes on from where it was: the next word, or the one before.
  const next = (row.nextElementSibling ?? row.previousElementSibling)?.dataset.word;
  try {
    learned = await invoke("forget_learned", { text });
    paintLearned();
    if (next !== undefined) focusLearned(next);
    else if (learned.words.length) $("#learned-find").focus();
    else $("[data-field=learn_typing]").focus();
    say(T.learned.forgot(text));
  } catch (error) {
    fail(T.learned.forget(text), error);
  }
});
$("#learned-clear").addEventListener("click", async () => {
  if ((await ask(T.learned.question, T.learned.answers)) !== "clear") return;
  try {
    learned = await invoke("clear_learned");
    paintLearned();
    // The button is gone with the words; the switch above may be off limits.
    const learn = $("[data-field=learn_typing]");
    (learn.disabled ? $("[data-field=smart_typing]") : learn).focus();
    say(T.learned.cleared);
  } catch (error) {
    fail(T.learned.clear, error);
  }
});

async function deleteMacro(key) {
  try {
    macros = await dropMacro(key);
    macrosSignature = JSON.stringify(macros);
    paintMacros();
    say(T.macro.deleted(key));
    return true;
  } catch (error) {
    fail("Xóa từ gõ tắt", error);
    paintMacros();
    return false;
  }
}

/* A rename is the new key stored first and the old one gone only after that
 * save succeeded: a refused save must never leave the person with neither. */
async function editMacro(entry, column, value) {
  if (!entry) return;
  if (column !== 0) {
    await writeMacro({ key: entry.key, value, enabled: entry.enabled });
    return;
  }
  const key = value.trim().toLowerCase();
  if (!key) {
    paintMacros(); // an empty trigger is not a shortcut
    return;
  }
  if (key === entry.key) return;
  if (macros.some((other) => other.key === key)) say(T.macro.replaced(key));
  const old = entry.key;
  if (await writeMacro({ key, value: entry.value, enabled: entry.enabled })) {
    await deleteMacro(old);
  }
}

async function importMacros(rows, how) {
  const wanted = how === "keep" ? keepExisting(macros, rows) : rows;
  try {
    macros = await saveMacros(wanted);
    macrosSignature = JSON.stringify(macros);
    paintMacros();
    say(T.macro.imported(wanted.length));
  } catch (error) {
    fail("Nhập bảng gõ tắt", error);
    paintMacros();
  }
}

/* ---- the per-app table --------------------------------------------------- */
function modeOf(entry) {
  return entry.excluded ? "excluded" : entry.language === "english" ? "english" : "vietnamese";
}

function paintApps() {
  const box = $("#apps");
  const list = $("#app-list");
  // An id with no app of its own — a service the daemon recorded when it came
  // frontmost — has no name and no place in the list.
  const named = apps.map((entry, index) => ({ entry, index })).filter(({ entry }) => entry.name);
  box.hidden = named.length > 0;
  box.textContent = named.length ? "" : T.appsEmpty;
  // A live update with the same apps, charset and install list draws the same
  // rows: replacing them would drop the keyboard focus of the person typing.
  const key = JSON.stringify({
    apps: apps.map((entry) => [entry.id, entry.name, entry.language, entry.encoding, entry.excluded]),
    encoding: view?.config?.encoding ?? "",
    choices: appChoices.map((row) => [row.id, row.name]),
  });
  const active = document.activeElement;
  const rowOfFocus = active && list.contains(active) ? active.closest("[data-app-id]") : null;
  const focus = rowOfFocus
    ? {
        id: rowOfFocus.dataset.appId,
        kind: active.id?.startsWith("app-mode-")
          ? "mode"
          : active.id?.startsWith("app-remove-")
            ? "remove"
            : "name",
      }
    : null;
  const rebuild = key !== appsPaintKey;
  if (rebuild) {
    appsPaintKey = key;
    list.innerHTML = named
      .map(
        ({ entry, index }) =>
          `<li class="app-row" data-app-id="${esc(entry.id)}"><button class="app-name" type="button" data-app="${index}" data-tip="Bảng mã riêng của ứng dụng">${esc(
            entry.name,
          )}${
            entry.encoding && entry.encoding !== view.config.encoding
              ? ` <span class="quiet">(${esc(label(T.encoding, entry.encoding))})</span>`
              : ""
          }</button><button class="gk-box" id="app-mode-${index}" type="button" data-tip="Cách gõ trong ứng dụng này"></button><button class="x" id="app-remove-${index}" data-remove-app="${index}" type="button" aria-label="${esc(
            T.removeApp,
          )} ${esc(entry.name)}">${CROSS}</button></li>`,
      )
      .join("");
  }
  // The box states the stored mode on every paint: Menu moves its own box
  // before onChange, so a refused save would otherwise keep the unsaved mode.
  for (const { entry, index } of named) {
    const box = $(`#app-mode-${index}`);
    if (!box) continue;
    Menu.set(box, {
      label: T.panel.modeLabel,
      options: T.appModes.map(([value, label]) => ({ value, label })),
      value: modeOf(entry),
      onChange: (mode) =>
        changeApp(index, (row) => {
          row.excluded = mode === "excluded";
          row.language = mode === "excluded" ? "" : mode;
        }),
    });
  }
  // The rows changed under the person (a mode choice, a remove, a live edit
  // from elsewhere): give the same control of the same app back its focus.
  if (rebuild && focus) {
    const index = apps.findIndex((entry) => entry.id === focus.id);
    const target =
      index < 0
        ? null
        : focus.kind === "mode"
          ? $(`#app-mode-${index}`)
          : focus.kind === "remove"
            ? $(`#app-remove-${index}`)
            : $$("#app-list .app-name").find(
                (button) => button.closest("[data-app-id]")?.dataset.appId === focus.id,
              );
    (target ?? $("#app-add"))?.focus();
  }
  $("#app-add-label").textContent = T.addApp[0];
  Menu.set($("#app-add"), {
    label: T.addApp[0],
    options: addableApps().map((row) => ({ value: row.id, label: row.name, detail: row.id })),
    value: null,
    placeholder: T.addApp[0],
    onChange: (id) => addApp(id),
  });
  if (popApp && apps.some((entry) => entry.id === popApp)) paintPopover();
  else if (popApp) hidePopover();
}

function addableApps() {
  const known = new Set(apps.map((entry) => entry.id));
  return appChoices.filter((row) => row.name && !known.has(row.id));
}

async function loadAppChoices() {
  appChoices = (await invoke("installed_apps")) ?? [];
}

async function refreshApps() {
  try {
    const rows = await loadApps();
    const signature = JSON.stringify(rows);
    if (signature === appsSignature) return;
    apps = rows;
    appsSignature = signature;
    paintApps();
  } catch (error) {
    report(`apps: ${error}`);
  }
}

let appsSignature = "";
/* What the per-app list currently draws: a live render that changes nothing
 * here must not replace the rows under a focused control. */
let appsPaintKey = "";

function addApp(id) {
  if (!id) return;
  const name = appChoices.find((row) => row.id === id)?.name ?? "";
  saveApp({ id, name, language: "vietnamese", encoding: "", excluded: false })
    .then((rows) => {
      apps = rows;
      appsSignature = JSON.stringify(apps);
      paintApps();
    })
    .catch((error) => fail("Thêm ứng dụng", error));
}

async function changeApp(index, change) {
  const row = { ...apps[index] };
  change(row);
  try {
    apps = await saveApp(row);
    appsSignature = JSON.stringify(apps);
    paintApps();
  } catch (error) {
    fail("Lưu ứng dụng", error);
    paintApps();
  }
}

/* The popover hangs off its own button: two lists (the mode and the charset)
 * and the one action that removes the app. */
function paintPopover() {
  const pop = $("#pop");
  const index = apps.findIndex((entry) => entry.id === popApp);
  if (index < 0) return hidePopover();
  const entry = apps[index];
  pop.innerHTML =
    `<h3>${esc(entry.name)}</h3>` +
    `<button class="pick" type="button" id="pop-encoding" data-tip="Bảng mã trong ứng dụng này"></button>`;
  Menu.set($("#pop-encoding"), {
    label: T.panel.encodingLabel,
    options: [{ value: "", label: T.keepEncoding }, ...T.encoding.map(([value, label, detail]) => ({ value, label, detail }))],
    value: entry.encoding,
    onChange: (encoding) => changeApp(index, (row) => (row.encoding = encoding)),
  });
  placePopover();
  if (!pop.matches(":popover-open")) pop.showPopover();
  $("#pop-encoding").focus();
}

/* The popover follows its button when the page reflows or scrolls under it. */
function placePopover() {
  const pop = $("#pop");
  const index = apps.findIndex((entry) => entry.id === popApp);
  const button = index >= 0 ? $(`[data-app="${index}"]`) : null;
  if (!button) return;
  const place = button.getBoundingClientRect();
  const height = pop.offsetHeight || 180;
  pop.style.left = `${Math.min(place.left, innerWidth - 280)}px`;
  pop.style.top = `${place.bottom + 8 + height > innerHeight ? place.top - 8 - height : place.bottom + 8}px`;
  button.setAttribute("aria-expanded", "true");
}

function hidePopover() {
  const pop = $("#pop");
  const button = popApp ? $(`[data-app="${apps.findIndex((entry) => entry.id === popApp)}"]`) : null;
  button?.removeAttribute("aria-expanded");
  if (pop.matches(":popover-open")) pop.hidePopover();
}

addEventListener("resize", () => popApp && placePopover());
document.addEventListener("scroll", () => popApp && placePopover(), true);

/* ---- the converter's actions -------------------------------------------- */
let convertTimer = 0;

async function runConvert() {
  const source = $("#conv-source");
  const result = $("#conv-result");
  const text = source.value;
  if (!text) {
    converted = "";
    result.value = "";
    return;
  }
  const convert = view.config.convert;
  try {
    const out = await invoke("convert_text", {
      text,
      from: convert.from,
      to: convert.to,
      case: convert.case,
      remove_marks: convert.remove_marks,
      alert_when_done: convert.alert_when_done,
    });
    if (source.value !== text) return; // a later keystroke won
    converted = out?.text ?? "";
    result.value = converted;
  } catch (error) {
    report(`convert_text: ${error}`);
  }
}

/* ---- the actions --------------------------------------------------------- */
function resetPermission() {
  invoke("reset_permission")
    .then(() => say("Đã cấp quyền lại từ đầu. Chọn goKeys trong danh sách nếu được hỏi."))
    .catch((error) => fail("Cấp quyền lại", error));
}

/* Ask the running old engine to quit. The daemon picks which one from the pause
 * in force and its refusal is shown as a sentence. */
function quitPredecessor(name) {
  invoke("quit_predecessor")
    .then(() => say(`Đã yêu cầu ${name} thoát. goKeys tự gõ lại khi ứng dụng đó đóng.`))
    .catch((error) => {
      report(`quit_predecessor: ${error}`);
      say(String(error));
    });
}

function retryDaemon() {
  invoke("retry_daemon")
    .then(() => say("Đang bật goKeys."))
    .catch((error) => fail("Bật goKeys", error));
}

function copyErrorInfo() {
  const d = view.daemon;
  const text = [
    `goKeys ${view.version}`,
    `keys_seen ${d.keys_seen}`,
    `last_latency_us ${d.last_latency_us}`,
    `max_latency_us ${d.max_latency_us}`,
    `dropped ${d.dropped}`,
    `uptime_ms ${d.uptime_ms}`,
    `permission ${d.permission}`,
    `last_error ${d.last_error ?? ""}`,
  ].join("\n");
  invoke("clipboard_write", { text })
    .then(() => say("Đã sao chép thông tin lỗi."))
    .catch((error) => fail("Sao chép thông tin lỗi", error));
}

/* ---- the controls -------------------------------------------------------- */
/* The four sentence pickers are attached once, with their names only: the
 * choices and the value arrive with the first render, which `Menu.set` applies
 * to the same state (an open list survives a repaint). */
const PICK_IDS = {
  "pick-lang": "Ngôn ngữ",
  "pick-method": "Kiểu gõ",
  "pick-encoding": "Bảng mã",
  "pick-tone": "Đặt dấu",
};
for (const [id, label] of Object.entries(PICK_IDS)) {
  Menu.attach($(`#${id}`), { label, options: [], value: undefined });
}

$("#try").addEventListener("input", runTyping);
$("#conv-source").addEventListener("input", () => {
  clearTimeout(convertTimer);
  convertTimer = setTimeout(runConvert, 120);
});
$("#xem").addEventListener("toggle", (event) => {
  if (event.target.open) runConvert();
});

$("#clipboard-convert").addEventListener("click", () => {
  if (nothingToConvert()) return say(T.convert.sameCharset);
  invoke("clipboard_convert")
    .then((out) => {
      if (!out) return say(T.convert.emptyClipboard);
      say(T.convert.done);
    })
    .catch((error) => fail("Chuyển văn bản", error));
});
$("#conv-copy").addEventListener("click", () => {
  if (!converted) return say(T.convert.emptyClipboard);
  invoke("clipboard_write", { text: converted })
    .then(() => say(T.convert.copy + " — xong."))
    .catch((error) => fail(T.convert.copy, error));
});
$("#conv-save").addEventListener("click", () => {
  if (!converted) return say(T.convert.emptyClipboard);
  invoke("save_text", { text: converted, name: "gokeys-chuyen-ma.txt" })
    .then((path) => path && say(`Đã lưu vào ${path}`))
    .catch((error) => fail(T.convert.save, error));
});

/* The engine's own typing test: the raw keys go through the real engine. */
async function runTyping() {
  const input = $("#try");
  const out = $("#out");
  try {
    const typed = await invoke("type_text", { text: input.value });
    out.textContent = typed?.output ?? "";
    // Longer than its box: show the word being typed, not the first one.
    out.scrollLeft = out.scrollWidth;
  } catch (error) {
    report(`type_text: ${error}`);
  }
}

/* The shortcut rows record; Esc cancels and Backspace clears (common.js). */
for (const [id, field] of [
  ["#hk-toggle", "switch_key_status"],
  ["#hk-convert", "convert_hotkey"],
]) {
  $(id).addEventListener("click", () => {
    if (recorder.active && recorder.field === field) recorder.cancel();
    else {
      recMessage = "";
      recorder.start(field);
    }
    paintChords();
  });
}
$("#conflict-clear").addEventListener("click", () => {
  const cleared = clearDuplicate(view?.config);
  if (cleared) persist((config) => (config.convert_hotkey = cleared.convert_hotkey));
});
$("#g-beep").addEventListener("change", (event) => {
  if (event.target.id !== "beep") return;
  const on = event.target.checked;
  const stored = view?.config?.switch_key_status ?? 0;
  persistField("switch_key_status", ((stored & ~0x8000) | (on ? 0x8000 : 0)) >>> 0);
});

$("#macros").addEventListener("change", (event) => {
  const target = event.target;
  // The row it was drawn in, not a position: a rename reorders the table.
  const row = target.closest("li") ? rowOf(target) : null;
  if (!row) {
    paintMacros(); // its row is gone: leave nothing half-edited on screen
    return;
  }
  if (target.dataset.en !== undefined) {
    writeMacro({ ...row, enabled: target.checked });
    return;
  }
  if (target.dataset.m !== undefined) {
    editMacro(row, Number(target.dataset.m), target.value);
  }
});
$("#macros").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-del]");
  if (!button) return;
  const gone = rowOf(button);
  if (!gone) return paintMacros();
  deleteMacro(gone.key);
});
$("#mlinks").addEventListener("click", (event) => {
  const button = event.target.closest("button");
  if (!button) return;
  if (button.id === "macros-all") {
    macrosAll = !macrosAll;
    paintMacros();
    return;
  }
  if (button.id === "macro-export") {
    invoke("export_macros")
      .then((path) => path && say(`Đã xuất ra ${path}`))
      .catch((error) => fail("Xuất ra tệp", error));
    return;
  }
  if (button.id === "macro-import") {
    invoke("import_macros")
      .then(async (rows) => {
        if (!rows) return; // cancelled
        if (!importNeedsQuestion(macros.length)) return importMacros(rows, "replace");
        const answer = await ask(
          T.macro.importQuestion(rows.length, macros.length),
          T.macro.importAnswers,
        );
        if (answer === "keep" || answer === "replace") importMacros(rows, answer);
      })
      .catch((error) => fail("Nhập từ tệp", error));
  }
});

/* Adding a shortcut: a key that exists replaces that entry's text. */
$("form[data-add]").addEventListener("submit", (event) => {
  event.preventDefault();
  const key = $("#m-key").value.trim().toLowerCase();
  const value = $("#m-value").value.trim();
  if (!key || !value) {
    (key ? $("#m-value") : $("#m-key")).focus();
    return;
  }
  if (macros.some((entry) => entry.key === key)) say(T.macro.replaced(key));
  // The new row lands at the end of the table; with eight shown it would be
  // behind "Xem tất cả", so the list opens on it.
  macrosAll = true;
  $("#m-key").value = "";
  $("#m-value").value = "";
  writeMacro({ key, value, enabled: true }).then(() => $("#m-key").focus());
});

/* The app list: a name opens its encoding popover, and the row's own controls
 * set the mode or remove the app. */
$("#app-list").addEventListener("click", (event) => {
  const remove = event.target.closest("[data-remove-app]");
  if (remove) {
    const gone = apps[Number(remove.dataset.removeApp)];
    if (!gone) return;
    removeApp(gone.id)
      .then((rows) => {
        apps = rows;
        appsSignature = JSON.stringify(apps);
        if (popApp === gone.id) {
          popApp = null;
          hidePopover();
        }
        paintApps();
      })
      .catch((error) => fail(T.removeApp, error));
    return;
  }
  const button = event.target.closest("button[data-app]");
  if (!button) return;
  popApp = apps[Number(button.dataset.app)]?.id ?? null;
  if (popApp) paintPopover();
});
$("#app-list").addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (popApp) hidePopover();
});
$("#pop").addEventListener("toggle", (event) => {
  if (event.newState !== "closed") return;
  if (popApp) {
    $(`[data-app="${apps.findIndex((entry) => entry.id === popApp)}"]`)?.removeAttribute("aria-expanded");
  }
  popApp = null;
});

$("#reset").addEventListener("click", async () => {
  const answer = await ask(T.reset.question, T.reset.answers);
  if (answer !== "reset") return;
  invoke("reset_config")
    .then((next) => next && render(next))
    .catch((error) => fail(T.reset.label, error));
});
$("#repo").addEventListener("click", () => {
  invoke("open_repo").catch((error) => fail("Mở GitHub", error));
});
$("#guide").addEventListener("click", () => {
  openSetup("method").catch((error) => fail(T.guide.review, error));
});
$("#support").addEventListener("click", () => {
  openSetup("support").catch((error) => fail(T.setup.pages[4].title, error));
});
$("#perm-fix").addEventListener("click", openGuideAtAccess);
$("#reset-permission").addEventListener("click", resetPermission);
$("#tt-sum").addEventListener("click", () => say(T.technical.copy));
$("#tt-list").addEventListener("click", () => copyErrorInfo());
$("#tt").addEventListener("toggle", (event) => {
  if (event.target.open) copyErrorInfo();
});

/* A checkbox that edits a setting says so with `data-field`. */
document.addEventListener("change", (event) => {
  const target = event.target;
  if (target.matches("input[type=checkbox][data-field]")) {
    persistField(target.dataset.field, target.checked);
  }
});

/* ---- the asked question ------------------------------------------------- */
/* A question with named answers, in the window's own surface: the webview's
 * `confirm()` is a web page dialog, which this app never shows. */
let askResolve = null;
$("#ask").addEventListener("cancel", () => {
  askResolve?.(null);
});
$("#ask-answers").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-answer]");
  if (button) askResolve?.(button.dataset.answer);
});

function ask(detail, answers) {
  return new Promise((resolve) => {
    const box = $("#ask");
    $("#ask-title").textContent = detail;
    $("#ask-detail").textContent = "";
    const row = $("#ask-answers");
    row.replaceChildren();
    for (const [id, text] of answers) {
      const button = document.createElement("button");
      button.className = id === "reset" || id === "replace" || id === "clear" ? "go" : "link";
      button.type = "button";
      button.textContent = text;
      button.dataset.answer = id;
      row.append(button);
    }
    askResolve = (answer) => {
      askResolve = null;
      box.close();
      resolve(answer);
    };
    box.showModal();
  });
}

/* A visible page is polled four times a second, so a switch made elsewhere
 * reaches it at once; a hidden one falls back to the cheap poll. */
function tellVisible() {
  invoke("set_visible", { surface: "window", visible: document.visibilityState === "visible" })?.catch(
    (error) => report(`set_visible: ${error}`),
  );
}

/* ---- boot ---------------------------------------------------------------- */
/* The page as the person left it before the guide took over: the scroll
 * position and what was half-typed. The guide is another document in this one
 * webview, so without this a look at it would drop both. Kept in
 * `sessionStorage`, which the window clears when it ends. */
const DRAFT_ID = "gokeys-draft";
function saveDraft() {
  const scroller = $("#b");
  try {
    sessionStorage.setItem(
      DRAFT_ID,
      JSON.stringify({
        page: activePage,
        request: view?.page_request ?? null,
        scroll: scroller?.scrollTop ?? 0,
        source: $("#conv-source")?.value ?? "",
        macros: [$("#m-key")?.value ?? "", $("#m-value")?.value ?? ""],
        typing: $("#try")?.value ?? "",
      }),
    );
  } catch (error) {
    report(`draft: ${error}`);
  }
}

/* The page is about to stop being the document — the guide opens over it,
 * from Settings, a notice or the panel — so its own state goes to
 * `sessionStorage` first. `pagehide` is the one event every navigation goes
 * through, whoever started it, and the write is synchronous. */
window.addEventListener("pagehide", () => {
  if (view) saveDraft();
});

function restoreDraft() {
  let saved = null;
  try {
    saved = JSON.parse(sessionStorage.getItem(DRAFT_ID) ?? "null");
  } catch (error) {
    report(`draft: ${error}`);
  }
  if (!saved) return;
  // A page the menu asked for while the guide was open wins over the draft's:
  // the render already opened it, and its request is newer than the saved one.
  const newerRequest =
    Number.isInteger(saved.request) &&
    Number.isInteger(view?.page_request) &&
    view.page_request > saved.request;
  if (saved.page && !newerRequest) showPage(saved.page);
  // A draft is one visit's, not a setting: put back once, then forget it so a
  // later open of Settings starts clean.
  try {
    sessionStorage.removeItem(DRAFT_ID);
  } catch (error) {
    report(`draft: ${error}`);
  }
  if (saved.source) {
    $("#conv-source").value = saved.source;
    runConvert();
  }
  if (saved.macros?.length === 2) {
    $("#m-key").value = saved.macros[0];
    $("#m-value").value = saved.macros[1];
  }
  if (saved.typing) {
    $("#try").value = saved.typing;
    runTyping();
  }
  // After the first paint, so the page is as tall as its content.
  requestAnimationFrame(() => {
    const scroller = $("#b");
    if (scroller) scroller.scrollTop = saved.scroll ?? 0;
  });
}

async function boot() {
  buildPage();
  if (!invoke) {
    say("Cửa sổ này cần Tauri: chạy scripts/run-ui.sh để mở bản thật.");
    return;
  }
  try {
    render(await invoke("view"));
    // After the first paint: the draft's two previews read the config, and the
    // scroll needs the page at its final height.
    restoreDraft();
  } catch (error) {
    fail("Đọc trạng thái", error);
  }
  await Promise.all([
    refreshMacros(),
    refreshLearned(),
    refreshApps(),
    loadAppChoices()
      .then(paintApps)
      .catch((error) => report(`installed_apps: ${error}`)),
  ]);
  macrosSignature = JSON.stringify(macros);
  appsSignature = JSON.stringify(apps);
  tellVisible();
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") recorder.blur();
    tellVisible();
  });
  try {
    await TAURI.event.listen("gokeys://view", (event) => {
      render(event.payload);
      // The two tables live outside the render: a change made by the panel or
      // by gokeysctl shows up here too.
      refreshMacros();
      refreshLearned();
      refreshApps();
    });
  } catch (error) {
    fail("Theo dõi bộ gõ", error);
  }
}

boot();
