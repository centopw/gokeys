/* The window: the setup as Vietnamese sentences on one page.
 *
 * Everything on screen comes from one `view` (Rust renders it), plus the two
 * tables the window edits (shortcuts, apps). A change is written as the
 * smallest patch onto the newest config; a render that arrives while a control
 * has focus, a popover is open or text is typed paints around them, never over
 * them. */

let view = null; // the last render from Rust
let macros = []; // the shortcut table as last read or saved
let apps = []; // the per-app table as last read or saved
let macrosAll = false; // whether the whole shortcut table is shown
/* The shortcut recorder, shared with the panel (`common.js`). */
const recorder = createRecorder({
  onHold: (hold) => invoke?.("hold_hotkeys", { hold })?.catch((error) => report(`hold_hotkeys: ${error}`)),
  onChange: () => paintChords(),
  onRefuse: (text) => recNote(text),
  onSave: (packed, field) => {
    if (field) persistField(field, withBeep(view?.config?.[field], packed));
  },
  onClear: (field) => {
    if (field) persistField(field, UNSET_CHORD);
  },
});
let recMessage = "";
let recTimer = 0;

/* The one line under the shortcut buttons: what is being heard, or why the
 * keys were refused. */
function recNote(text) {
  recMessage = text;
  paintChords();
  clearTimeout(recTimer);
  recTimer = setTimeout(() => {
    recMessage = "";
    paintChords();
  }, 4000);
}
let popApp = null; // the app whose popover is open, by id
let converted = ""; // the last conversion, for Chép kết quả / Ghi ra tệp
let appChoices = []; // the installed bundles "Thêm ứng dụng" offers
let routed = null; // the last row Rust asked the window to scroll to

const $ = (selector, node = document) => node.querySelector(selector);
const $$ = (selector, node = document) => [...node.querySelectorAll(selector)];
const esc = (text) =>
  String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

const baseHint = "Bấm vào chữ màu xanh để đổi. Mọi thay đổi có hiệu lực ngay.";
let hintTimer = 0;

/* The footer's one line: a hovered control's own explanation, else what just
 * happened, else the standing invitation. */
function say(text) {
  $("#hint").textContent = text;
  clearTimeout(hintTimer);
  hintTimer = setTimeout(() => ($("#hint").textContent = baseHint), 4000);
}

function report(message) {
  try {
    invoke?.("log", { message });
  } catch {
    /* nothing to report to: the window says it itself */
  }
}

/* A failure the person reads: a plain Vietnamese sentence; the raw text goes to
 * the terminal. */
function fail(title, error) {
  report(`${title}: ${error}`);
  say(`${title}. Chi tiết đã ghi vào nhật ký của ứng dụng.`);
}

/* ---- the shortcut chords ------------------------------------------------- */
function chordButton(slot, field) {
  const stored = view?.config?.[field];
  if (recorder.active && recorder.field === field) return { text: recorder.label, rec: true };
  const label = storedChordLabel(stored);
  return { text: label === "chưa đặt" ? "Đặt phím" : label, rec: false };
}

function paintChords() {
  const fields = ["switch_key_status", "convert_hotkey"];
  fields.forEach((field, slot) => {
    const button = slot === 0 ? $("#hk-toggle") : $("#hk-convert");
    const state = chordButton(slot, field);
    button.textContent = state.text;
    button.classList.toggle("rec", state.rec);
    button.classList.toggle("none", state.text === "chưa đặt" && !state.rec);
    button.setAttribute(
      "aria-label",
      `${HOTKEYS[field]}: ${state.rec ? "đang ghi" : storedChordLabel(view?.config?.[field])}`,
    );
  });
  const beep = $("#beep");
  if (beep) beep.checked = Boolean((view?.config?.switch_key_status ?? 0) & 0x8000);
  const hint = $("#rec-hint");
  if (hint) {
    // A refusal is the louder line: it says why the keys did nothing.
    const said = recMessage || (recorder.active ? recorder.note : "");
    hint.hidden = !said;
    hint.textContent = said;
  }
  const conflict = $("#conflict");
  const clash = hotkeyClash(view?.config);
  conflict.hidden = !clash;
  if (clash) {
    $("#conflict-text").textContent = `Trùng tổ hợp ${chordLabel(view?.config?.switch_key_status)} với Chuyển mã nhanh.`;
  }
}

document.addEventListener("keydown", (event) => {
  if (recorder.keydown(event)) event.stopPropagation();
});
document.addEventListener("keyup", (event) => {
  if (recorder.keyup(event)) event.stopPropagation();
});
// A click elsewhere, or the window losing focus, ends recording.
document.addEventListener("pointerdown", (event) => {
  if (recorder.active && !event.target.closest?.("[data-hk], #rec-hint")) recorder.blur();
}, true);
window.addEventListener("blur", () => recorder.blur());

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
    fail("Không lưu được cài đặt", error);
  }
}

async function persist(change) {
  try {
    const next = await save(change);
    if (next) render(next);
    return Boolean(next);
  } catch (error) {
    fail("Không lưu được cài đặt", error);
    return false;
  }
}

/* ---- rendering ----------------------------------------------------------- */
function render(next) {
  if (next) view = next;
  if (!view) return;
  // While the replaced app's settings are still being taken over, the page is
  // one sentence: showing a default document would read as the person's own.

  paintSentence();
  paintSwitches();
  paintConverter();
  paintConvertAction();
  paintNotice();
  paintFooter();
  paintEngine();
  paintChords();
  paintSystems();
  paintRoute();
}

/* `--page <old name>` and the menu's items land on the row that replaced the
 * old page, so every existing shortcut still goes where it says. */
const ROW = {
  "": "",
  "tong-quan": "",
  "phim-tat": "phim",
  "go-tat": "tat",
  "chuyen-ma": "ma",
  "ung-dung": "app",
  "gioi-thieu": "may",
};

function paintRoute() {
  if (typeof view.page !== "string" || view.page === routed) return;
  routed = view.page;
  const id = ROW[view.page];
  if (!id) return;
  $(`#${id}`)?.scrollIntoView({ block: "start" });
}

/* The sentence's four pickers, and the tone that shares its row. */
function paintSentence() {
  const config = view.config;
  const pairs = [
    ["lang", LANGS, config.language, (value) => value === "english" ? "tiếng Anh" : "tiếng Việt"],
    ["method", METHODS, config.method, (value) => label(METHODS, value)],
    ["encoding", ENCODINGS, config.encoding, (value) => label(ENCODINGS, value)],
    ["tone", TONES, config.modern_orthography ? "modern" : "old", (value) => label(TONES, value)],
  ];
  for (const [name, options, value, text] of pairs) {
    const select = $(`#f-${name}`);
    if (select && select.value !== value) select.value = value;
    $(`#tx-${name}`).textContent = text(value);
  }
}

function paintSwitches() {
  // Every box is drawn from the stored value, focused or not: a control that
  // kept a stale value would send a change nobody made (`verifier #302` item 5).
  for (const box of $$("input[data-field]")) {
    const value = Boolean(readField(view.config, box.dataset.field));
    if (box.checked !== value) box.checked = value;
  }
}

function paintConverter() {
  const convert = view.config.convert;
  for (const [name, options, value] of [
    ["cf", ENCODINGS, convert.from],
    ["ct", ENCODINGS, convert.to],
    ["cc", CASES, convert.case],
  ]) {
    const id = name === "cf" ? "f-cfrom" : name === "ct" ? "f-cto" : "f-ccase";
    const select = $(`#${id}`);
    if (select && select.value !== value) select.value = value;
  }
  $("#tx-cfrom").textContent = label(ENCODINGS, convert.from);
  $("#tx-cto").textContent = label(ENCODINGS, convert.to);
  $("#tx-ccase").textContent = label(CASES, convert.case);
}

function paintFooter() {
  const daemon = view.daemon;
  const status = $("#st");
  if (!daemon.connected) {
    status.textContent = "Chưa chạy";
    status.className = "bad";
  } else if (daemon.paused_by_engine) {
    status.textContent = "Tạm dừng";
    status.className = "bad";
  } else if (daemon.paused_by) {
    status.textContent = "Tạm dừng";
    status.className = "bad";
  } else if (daemon.health === "healthy") {
    status.textContent = "Đang nhận phím";
    status.className = "";
  } else {
    status.textContent = daemon.reason;
    status.className = "bad";
  }
}

function paintSystems() {
  $("#version").textContent = `Phiên bản ${view.version}`;
  $("#version").title = `Cấu hình: ${view.config_path}`;
}

/* The one notice above the sentence: the most serious state still true, with
 * its one fixing button. Order follows what stops typing, worst first. */
function noticeOf() {
  const daemon = view.daemon;
  const config = view.config;
  const permission = daemon.permission;
  // A config.json that could not be read was replaced by defaults; without
  // this line the person's settings would vanish without a word.
  if (view.notice) {
    return {
      title: "Cài đặt cũ không đọc được",
      detail: view.notice,
      icon: true,
    };
  }
  if (daemon.connected && permission === "missing") {
    return {
      title: "goKeys chưa gõ được trong ứng dụng khác",
      detail: "Mở Cài đặt hệ thống và bật goKeys trong mục Trợ năng. Nếu chưa thấy tên, kéo biểu tượng này vào danh sách.",
      go: ["Mở Cài đặt", () => openPane("accessibility")],
      link: ["Bắt đầu lại", () => resetPermission()],
      icon: true,
    };
  }
  if (daemon.connected && permission === "partial") {
    return {
      title: "Đã cấp Trợ năng, còn thiếu Giám sát đầu vào",
      detail: "Bật goKeys trong Giám sát đầu vào để bắt được phím.",
      go: ["Mở Cài đặt", () => openPane("input-monitoring")],
    };
  }
  if (daemon.connected && permission === "stale-entry") {
    return {
      title: "Quyền cũ không còn hiệu lực",
      detail: "Bản build đã đổi chữ ký nên macOS bỏ qua mục quyền cũ.",
      go: ["Mở Cài đặt", () => openPane("accessibility")],
      link: ["Bắt đầu lại", () => resetPermission()],
      icon: true,
    };
  }
  if (daemon.connected && permission === "revoked-while-running") {
    return {
      title: "Quyền vừa bị thu hồi",
      detail: "Bộ gõ đã dừng bắt phím cho tới khi được cấp lại.",
      go: ["Mở Cài đặt", () => openPane("accessibility")],
    };
  }
  if (!daemon.connected) {
    return {
      title: daemon.retry ? "Không khởi động lại được bộ gõ" : "Bộ gõ chưa chạy",
      detail: daemon.retry
        ? daemon.reason
        : "Các tuỳ chọn vẫn được lưu và dùng ngay khi bộ gõ chạy lại.",
      go: ["Bật goKeys", () => retryDaemon()],
    };
  }
  if (daemon.paused_by_engine) {
    const name = daemon.paused_by_engine;
    return {
      title: `${name} vẫn đang chạy nên goKeys tạm dừng gõ.`,
      detail: `Thoát ${name} để gõ tiếp.`,
      go: [`Thoát ${name}`, () => quitPredecessor(name)],
    };
  }
  if (daemon.paused_by) {
    return {
      title: "Bộ gõ đang tạm dừng",
      detail: `${daemon.paused_by} đang giữ bàn phím. Bộ gõ tự chạy lại khi ứng dụng đó nhả phím.`,
    };
  }
  if (config.encoding !== "unicode") {
    return {
      title: `Bảng mã đang là ${label(ENCODINGS, config.encoding)}`,
      detail: "Chữ có thể hiện sai trong ứng dụng thông thường.",
      go: ["Dùng Unicode", () => persist((config) => (config.encoding = "unicode"))],
    };
  }
  if (daemon.warning) {
    return { title: "Bộ gõ báo một vấn đề", detail: daemon.warning };
  }
  if (daemon.last_error) {
    return {
      title: "Lỗi trong lần chạy này",
      detail: "Chi tiết đã ghi vào nhật ký của ứng dụng.",
    };
  }
  return null;
}

function paintNotice() {
  const notice = noticeOf();
  const box = $("#note");
  box.hidden = !notice;
  if (!notice) return;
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
  $("#stat-keys").textContent = daemon.connected ? String(daemon.keys_seen) : "—";
  $("#stat-latency").textContent = daemon.connected
    ? `${millis(daemon.last_latency_us)}, cao nhất ${millis(daemon.max_latency_us)}`
    : "—";
  $("#stat-dropped").textContent = daemon.connected ? String(daemon.dropped) : "—";
  $("#stat-uptime").textContent = daemon.connected ? duration(daemon.uptime_ms) : "—";
  $("#stat-error").textContent = daemon.connected
    ? daemon.last_error
      ? "có lỗi; chi tiết đã ghi vào nhật ký"
      : "Không có"
    : "chưa có bộ gõ";
  const granted = daemon.connected && daemon.permission === "granted";
  const partial = daemon.connected && daemon.permission === "partial";
  $("#perm-line").textContent = !daemon.connected
    ? "Chưa kiểm tra quyền: bộ gõ chưa chạy."
    : `Quyền Trợ năng ${granted ? "đã cấp" : "chưa cấp"}, Giám sát đầu vào ${
        granted ? "đã cấp" : partial ? "còn thiếu" : "chưa cấp"
      }.`;
}

/* ---- the actions --------------------------------------------------------- */
function openPane(pane) {
  invoke("open_pane", { pane })
    .then(() => say("Đã mở Cài đặt hệ thống. Chọn goKeys trong danh sách."))
    .catch((error) => fail("Không mở được Cài đặt", error));
}

function resetPermission() {
  invoke("reset_permission")
    .then((reset) => say(`Đã chép lệnh xoá mục quyền cũ. ${reset.explanation}`))
    .catch((error) => fail("Không chép được lệnh", error));
}

/* Ask the running old engine to quit. The daemon decides whether it may (it
 * will not kill another app); until it can, its own error text is what the
 * person reads, not a claim that something happened. */
function quitPredecessor(name) {
  invoke("quit_predecessor")
    .then(() => say(`Đã yêu cầu ${name} thoát. Bộ gõ tự chạy lại khi ứng dụng đó đóng.`))
    .catch((error) => {
      report(`quit_predecessor: ${error}`);
      say(`Chưa thoát được ${name}: ${String(error)}`);
    });
}

function retryDaemon() {
  invoke("retry_daemon")
    .then(() => say("Đang bật goKeys. Trạng thái mới hiện trong vài giây."))
    .catch((error) => fail("Không bật được goKeys", error));
}

/* ---- the shortcut table -------------------------------------------------- */
function macroRow(entry) {
  // The tick is a direct child of the row's own grid: wrapped in a label it sat
  // a few pixels above the text it belongs to.
  return `<li class="m${entry.enabled ? "" : " off"}" data-macro="${esc(entry.key)}">
<input type="checkbox" data-en="1" aria-label="Dùng ${esc(entry.key)}"${entry.enabled ? " checked" : ""}>
<input class="k" data-m="0" value="${esc(entry.key)}" aria-label="Viết tắt" spellcheck="false">
<input class="v" data-m="1" value="${esc(entry.value)}" aria-label="Thay bằng ${esc(entry.key)}" spellcheck="false">
<button class="x" data-del="1" aria-label="Xoá ${esc(entry.key)}"><svg viewBox="0 0 12 12" width="12" height="12"><path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg></button></li>`;
}

/* The row the person is typing in, if its text is not stored yet: a poll that
 * rebuilt the list under them would put back the old text mid-word. */
function macroBeingEdited(list) {
  const active = document.activeElement;
  if (!active || !list.contains(active) || active.dataset.m === undefined) return null;
  const row = rowOf(active);
  if (!row) return null;
  const stored = active.dataset.m === "0" ? row.key : row.value;
  return active.value !== stored ? active : null;
}

/* The stored row a control belongs to, by the key its list item was drawn
 * with. An index would point into a table that a rename has already reordered
 * (`verifier #314`). */
function rowOf(node) {
  const key = node.closest("li")?.dataset.macro;
  return key === undefined ? null : macros.find((entry) => entry.key === key) ?? null;
}

function paintMacros() {
  const list = $("#macros");
  if (macroBeingEdited(list)) return;
  // The poll repaints nothing that did not change; a save does change the
  // table, so the control the person was in is found again by its row and
  // column rather than by node identity.
  const active = document.activeElement;
  const focus = active && list.contains(active) ? {
    row: active.closest("li")?.dataset.macro ?? null,
    field: active.dataset.m ?? active.dataset.en ?? active.tagName.toLowerCase(),
  } : null;
  const shown = macrosAll ? macros : macros.slice(0, 8);
  list.innerHTML = shown.map(macroRow).join("");
  if (focus?.row) {
    const row = [...list.querySelectorAll("li")].find((item) => item.dataset.macro === focus.row);
    [...(row?.querySelectorAll("input,button") ?? [])]
      .find((node) => (node.dataset.m ?? node.dataset.en ?? node.tagName.toLowerCase()) === focus.field)
      ?.focus();
  }
  const links = [];
  if (macros.length > 8) {
    links.push(
      `<button class="link" id="macros-all">${macrosAll ? "Thu gọn" : `Xem cả ${macros.length} mục`}</button>`,
    );
  }
  links.push('<button class="link" id="macro-import">Nhập từ tệp</button>');
  if (macros.length) links.push('<button class="link" id="macro-export">Xuất ra tệp</button>');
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

/** Store one row; the answer is the whole table as the engine has it. */
async function writeMacro(row) {
  try {
    macros = await saveMacro(row);
    macrosSignature = JSON.stringify(macros);
    paintMacros();
    say(`Đã lưu ${macros.length} mục gõ tắt.`);
    return true;
  } catch (error) {
    // The control shows what was typed; the table says what is stored. Leave
    // the cell first, or the guard below would keep the refused text on screen.
    document.activeElement?.blur();
    fail("Không lưu được bảng gõ tắt", error);
    paintMacros();
    return false;
  }
}

/** Import a whole `.txt` table: kept-out old rows or the file's rows alone. */
async function importMacros(rows, how) {
  const wanted = how === "keep" ? keepExisting(macros, rows) : rows;
  try {
    macros = await saveMacros(wanted);
    macrosSignature = JSON.stringify(macros);
    paintMacros();
    say(`Đã nhập ${wanted.length} mục gõ tắt.`);
  } catch (error) {
    fail("Không lưu được bảng gõ tắt", error);
    paintMacros();
  }
}

/** Forget one row by its stored key. */
async function deleteMacro(key) {
  try {
    macros = await dropMacro(key);
    macrosSignature = JSON.stringify(macros);
    paintMacros();
    say("Đã xoá một mục gõ tắt.");
    return true;
  } catch (error) {
    fail("Không xoá được mục gõ tắt", error);
    paintMacros();
    return false;
  }
}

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
  const clash = macros.some((other) => other.key === key);
  if (clash) say(`“${key}” đã có: thay nội dung của mục đó.`);
  // Renaming is the new key stored first and the old one gone only after that
  // save succeeded: a refused save must never leave the person with neither.
  const old = entry.key;
  if (await writeMacro({ key, value: entry.value, enabled: entry.enabled })) {
    await deleteMacro(old);
  }
}

/* ---- the app table ------------------------------------------------------- */
const WHERE = ["Gõ tiếng Việt trong", "Gõ tiếng Anh trong", "Không gõ trong"];

function paintApps() {
  const box = $("#apps");
  // An id with no app of its own — a CoreServices service the daemon recorded
  // when it came frontmost — has no name and no place in the sentence. The app's
  // own name comes from the store, so this is right on the first paint.
  const named = apps.map((entry, index) => ({ entry, index })).filter(({ entry }) => entry.name);
  const add = `<label class="pick" data-d="Đặt cách gõ riêng cho một ứng dụng">Thêm ứng dụng<select id="app-add" aria-label="Thêm ứng dụng"><option value="">Chọn ứng dụng</option></select></label>`;
  if (!named.length) {
    box.innerHTML = `Mọi ứng dụng dùng chung cài đặt ở trên. ${add}`;
  } else {
    const groups = [0, 1, 2].map((mode) =>
      named
        .filter(({ entry }) => (entry.excluded ? 2 : entry.language === "english" ? 1 : 0) === mode)
        .map(
          ({ entry, index }) =>
            `<button class="pick" data-app="${index}" data-d="Đổi cách gõ và bảng mã cho ${esc(entry.name)}">${esc(entry.name)}${
              // Only the app that differs from the general setting says so;
              // "(Unicode)" on every row was noise that hid the difference.
              entry.encoding && entry.encoding !== view.config.encoding
                ? ` (${esc(label(ENCODINGS, entry.encoding))})`
                : ""
            }</button>`,
        ),
    );
    box.innerHTML =
      groups
        .map((buttons, mode) => (buttons.length ? `${WHERE[mode]} ${buttons.join(", ")}.` : ""))
        .filter(Boolean)
        .join(" ") +
      " " +
      add;
  }
  fillAppChoices();
  if (popApp && apps.some((entry) => entry.id === popApp)) paintPopover();
  else if (popApp) hidePopover();
}

function fillAppChoices() {
  const select = $("#app-add");
  if (!select) return;
  const known = new Set(apps.map((entry) => entry.id));
  const options = appChoices
    .filter((row) => !known.has(row.id))
    .map((row) => `<option value="${esc(row.id)}">${esc(row.name)}</option>`);
  select.innerHTML = `<option value="">Chọn ứng dụng</option>${options.join("")}`;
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

async function changeApp(index, change) {
  const row = { ...apps[index] };
  change(row);
  try {
    apps = await saveApp(row);
    appsSignature = JSON.stringify(apps);
    paintApps();
  } catch (error) {
    fail("Không lưu được ứng dụng", error);
  }
}

function paintPopover() {
  const pop = $("#pop");
  const index = apps.findIndex((entry) => entry.id === popApp);
  if (index < 0) return hidePopover();
  const entry = apps[index];
  const mode = entry.excluded ? "excluded" : entry.language || "vietnamese";
  pop.innerHTML = `<h3>${esc(entry.name)}</h3>${APP_MODES.map(
    ([value, text]) =>
      `<label class="o"><input type="radio" name="ap" data-mode="${esc(value)}"${mode === value ? " checked" : ""}>${text}</label>`,
  ).join("")}<label class="enc">Bảng mã<select id="pop-encoding" aria-label="Bảng mã cho ${esc(entry.name)}"><option value="">Giữ nguyên</option>${ENCODINGS.map(
    ([value, text]) => `<option value="${esc(value)}"${entry.encoding === value ? " selected" : ""}>${esc(text)}</option>`,
  ).join("")}</select></label><button class="rm" id="pop-remove">Bỏ khỏi danh sách</button>`;
  placePopover();
  if (!pop.matches(":popover-open")) pop.showPopover();
  $("input:checked", pop)?.focus();
}

/* The popover hangs off its own button: a page that reflows or scrolls under it
 * (a row wrapped after a render) moves the anchor, so the box moves too. */
function placePopover() {
  const pop = $("#pop");
  const index = apps.findIndex((entry) => entry.id === popApp);
  const button = index >= 0 ? $(`[data-app="${index}"]`) : null;
  if (!button) return;
  const place = button.getBoundingClientRect();
  const height = pop.offsetHeight || 180;
  pop.style.left = `${Math.min(place.left, innerWidth - 264)}px`;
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
// Capture, because the window's own main element is what scrolls.
document.addEventListener("scroll", () => popApp && placePopover(), true);

/* ---- the converter ------------------------------------------------------- */
let convertTimer = 0;

async function runConvert() {
  const source = $("#conv-source");
  const result = $("#conv-result");
  if (!source || !result) return;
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

/* ---- the typing test ----------------------------------------------------- */
async function runTyping() {
  const input = $("#try");
  const out = $("#out");
  if (!input || !out) return;
  const text = input.value;
  typedFor = text;
  try {
    const typed = await invoke("type_text", { text });
    if (input.value !== text) return; // a later keystroke won
    out.textContent = typed?.output ?? "";
  } catch (error) {
    report(`type_text: ${error}`);
  }
}

/* ---- questions the window asks itself ------------------------------------ */
/* A question with named answers, in the window's own surface: the webview's
 * `confirm()` is a web page dialog, which this app never shows. */
let askResolve = null;
$("#ask").addEventListener("cancel", () => {
  // Escape: the question's own answer is "do nothing".
  askResolve?.(null);
});
$("#ask-answers").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-answer]");
  if (button) askResolve?.(button.dataset.answer);
});

function ask(title, detail, answers) {
  return new Promise((resolve) => {
    const box = $("#ask");
    $("#ask-title").textContent = title;
    $("#ask-detail").textContent = detail;
    const row = $("#ask-answers");
    row.replaceChildren();
    for (const [id, text, primary] of answers) {
      const button = document.createElement("button");
      button.className = primary ? "go" : "link";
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
async function boot() {
  if (!invoke) {
    say("Cửa sổ này cần Tauri: chạy scripts/run-ui.sh để mở bản thật.");
    return;
  }
  try {
    render(await invoke("view"));
  } catch (error) {
    fail("Không đọc được trạng thái", error);
  }
  await Promise.all([refreshMacros(), refreshApps(), loadAppChoices().catch((error) => report(`installed_apps: ${error}`))]);
  paintMacros();
  paintApps();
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
      refreshApps();
    });
  } catch (error) {
    fail("Không nghe được cập nhật từ bộ gõ", error);
  }
}

/* ---- one listener for the whole page ------------------------------------- */
document.addEventListener("pointerover", (event) => {
  const target = event.target.closest?.("[data-d]");
  if (!target) return;
  clearTimeout(hintTimer);
  $("#hint").textContent = target.dataset.d;
});
document.addEventListener("pointerout", (event) => {
  const target = event.target.closest?.("[data-d]");
  if (!target) return;
  $("#hint").textContent = baseHint;
});
document.addEventListener("focusin", (event) => {
  const target = event.target.closest?.("[data-d]");
  if (target) $("#hint").textContent = target.dataset.d;
});
document.addEventListener("focusout", () => ($("#hint").textContent = baseHint));

/* Every control that edits a setting says so with `data-field`, and the value
 * it carries is the config's. The tone row is the one menu that is a flag: its
 * two words are the two positions of `modern_orthography`. */
document.addEventListener("change", (event) => {
  const target = event.target;
  if (target.matches("select[data-field]")) {
    const field = target.dataset.field;
    persistField(field, field === "modern_orthography" ? target.value === "modern" : target.value);
  } else if (target.matches("input[type=checkbox][data-field]")) {
    persistField(target.dataset.field, target.checked);
  }
});

/* The converter's two actions. */
$("#conv-source").addEventListener("input", () => {
  clearTimeout(convertTimer);
  convertTimer = setTimeout(runConvert, 120);
});
/* Converting a text to the charset it is already in, with nothing else asked,
 * cannot change a character: say that instead of a success line about zero. */
function nothingToConvert() {
  const convert = view.config.convert;
  return convert.from === convert.to && convert.case === "none" && !convert.remove_marks;
}

/* Converting to the charset a text is already in changes no character: the
 * action says so and is turned off, instead of a success line about nothing. */
function paintConvertAction() {
  const button = $("#clipboard-convert");
  if (!button) return;
  const idle = nothingToConvert();
  button.disabled = idle;
  button.title = idle ? "Hai bảng mã giống nhau, không có gì để đổi" : "";
}

$("#clipboard-convert").addEventListener("click", () => {
  if (nothingToConvert()) {
    return say("Hai bảng mã giống nhau, không có gì để đổi");
  }
  invoke("clipboard_convert")
    .then((out) => {
      if (!out) return say("Clipboard trống: sao chép một đoạn văn bản rồi thử lại.");
      say(`Đã chuyển clipboard: ${out.changed} ký tự thay đổi.`);
    })
    .catch((error) => fail("Không chuyển được clipboard", error));
});
$("#conv-copy").addEventListener("click", () => {
  if (!converted) return say("Chưa có kết quả: dán văn bản vào khung để xem trước.");
  invoke("clipboard_write", { text: converted })
    .then(() => say(`Đã chép ${[...converted].length} ký tự vào clipboard.`))
    .catch((error) => fail("Không chép được", error));
});
$("#conv-save").addEventListener("click", () => {
  if (!converted) return say("Chưa có kết quả: dán văn bản vào khung để xem trước.");
  invoke("save_text", { text: converted, name: "gokeys-chuyen-ma.txt" })
    .then((path) => path && say(`Đã ghi ${path}`))
    .catch((error) => fail("Không ghi được tệp", error));
});

/* The typing test runs through the real engine in this process. */
$("#try").addEventListener("input", runTyping);

/* The shortcuts: click a cap to record, Escape cancels, Backspace clears. */
$("#hk-toggle").addEventListener("click", () => {
  const field = "switch_key_status";
  if (recorder.active && recorder.field === field) recorder.cancel();
  else recorder.start(field);
  paintChords();
});
$("#hk-convert").addEventListener("click", () => {
  const field = "convert_hotkey";
  if (recorder.active && recorder.field === field) recorder.cancel();
  else recorder.start(field);
  paintChords();
});
/* The beep is bit 0x8000 of the toggle chord: one click, one save, and the
 * chord itself is kept (`withBeep`). */
$("#beep").addEventListener("change", (event) => {
  const on = event.target.checked;
  const stored = view?.config?.switch_key_status ?? 0;
  persistField("switch_key_status", ((stored & ~0x8000) | (on ? 0x8000 : 0)) >>> 0);
});
$("#conflict-clear").addEventListener("click", () => {
  // The quick-convert chord goes; the toggle is the one a person cannot type
  // without, so the clash never decides against it.
  const cleared = clearDuplicate(view?.config);
  if (!cleared) return;
  persistField("convert_hotkey", cleared.convert_hotkey).then(() => {
    say("Đã bỏ phím Chuyển mã nhanh. Phím đổi Việt / Anh giữ nguyên.");
  });
});

/* Details is a `<details>`: its summary is the control the keyboard uses. */

/* System: reset asks first; source code opens in the browser. */
$("#reset").addEventListener("click", () => {
  ask(
    "Cài đặt gốc",
    "Mọi tuỳ chọn trở về như bản cài mới. Bảng gõ tắt và danh sách ứng dụng vẫn giữ nguyên.",
    [
      ["cancel", "Huỷ"],
      ["reset", "Về cài đặt gốc", true],
    ],
  ).then((answer) => {
    if (answer !== "reset") return;
    invoke("reset_config")
      .then((next) => {
        render(next);
        say("Đã về cài đặt gốc.");
      })
      .catch((error) => fail("Không đặt lại được", error));
  });
});
$("#repo").addEventListener("click", () => {
  invoke("open_repo").catch((error) => fail("Không mở được liên kết", error));
});

/* The shortcut table's controls, wherever they are drawn. */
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
  deleteMacro(gone.key).then((done) => done && say(`Đã xoá “${gone.key}”.`));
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
      .then((path) => path && say(`Đã xuất bảng gõ tắt ra ${path}`))
      .catch((error) => fail("Không xuất được", error));
    return;
  }
  if (button.id === "macro-import") {
    invoke("import_macros")
      .then(async (rows) => {
        if (!rows) return; // cancelled
        if (!importNeedsQuestion(macros.length)) return importMacros(rows, "replace");
        const answer = await ask(
          "Nhập bảng gõ tắt",
          `Tệp có ${rows.length} mục. Bảng hiện tại có ${macros.length} mục.`,
          [
            ["keep", "Giữ mục cũ, thêm mục mới", true],
            ["replace", "Thay cả bảng"],
          ],
        );
        if (answer === "keep" || answer === "replace") importMacros(rows, answer);
      })
      .catch((error) => fail("Không nhập được", error));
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
  const known = macros.some((entry) => entry.key === key);
  if (known) say(`“${key}” đã có: thay nội dung của mục đó.`);
  // The new row lands at the end of the table; with eight shown it would be
  // behind "Xem cả", so the list opens on it.
  macrosAll = true;
  $("#m-key").value = "";
  $("#m-value").value = "";
  writeMacro({ key, value, enabled: true }).then(() => $("#m-key").focus());
});

/* The app sentence: a name opens its popover, the add menu picks a real app. */
$("#apps").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-app]");
  if (!button) return;
  popApp = apps[Number(button.dataset.app)]?.id ?? null;
  if (popApp) paintPopover();
});
$("#apps").addEventListener("change", (event) => {
  const select = event.target.closest("#app-add");
  if (!select || !select.value) return;
  const chosen = select.value;
  const row = { id: chosen, name: nameOfApp(chosen), language: "vietnamese", encoding: "", excluded: false };
  saveApp(row)
    .then((rows) => {
      apps = rows;
      appsSignature = JSON.stringify(apps);
      loadAppChoices().then(paintApps).catch((error) => report(`installed_apps: ${error}`));
    })
    .catch((error) => fail("Không thêm được", error));
});

/* The popover: the mode, the charset, or removing the app. */
$("#pop").addEventListener("change", (event) => {
  const index = apps.findIndex((entry) => entry.id === popApp);
  if (index < 0) return;
  if (event.target.dataset.mode) {
    const mode = event.target.dataset.mode;
    changeApp(index, (row) => {
      row.excluded = mode === "excluded";
      row.language = mode === "excluded" ? "" : mode;
    });
  } else if (event.target.id === "pop-encoding") {
    const encoding = event.target.value;
    changeApp(index, (row) => (row.encoding = encoding));
  }
});
$("#pop").addEventListener("click", (event) => {
  if (event.target.id !== "pop-remove") return;
  const index = apps.findIndex((entry) => entry.id === popApp);
  if (index < 0) return;
  const name = apps[index].name;
    removeApp(apps[index].id)
    .then((rows) => {
      apps = rows;
      appsSignature = JSON.stringify(apps);
      popApp = null;
      loadAppChoices().then(paintApps).catch((error) => report(`installed_apps: ${error}`));
      say(`Đã bỏ “${name}” khỏi danh sách.`);
    })
    .catch((error) => fail("Không xoá được", error));
});
$("#pop").addEventListener("toggle", (event) => {
  if (event.newState !== "closed") return;
  if (popApp) {
    $(`[data-app="${apps.findIndex((entry) => entry.id === popApp)}"]`)?.removeAttribute("aria-expanded");
  }
  popApp = null;
});

/* The app's name from the id, for an app just added from the picker. */
/* The name of an installed app, straight from the list the person picked
 * from. Nothing is invented from an id: a wrong name would be saved into the
 * table and shown back (`verifier`, 13:09 build). */
function nameOfApp(id) {
  return appChoices.find((row) => row.id === id)?.name ?? "";
}

boot();
