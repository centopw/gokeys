/* The first-run guide (Guided Setup A) and "Xem lại hướng dẫn".
 *
 * One page at a time: typing style, behavior, permissions, ready, optional
 * support. Every control writes the real config through the same commands the
 * window uses (`set_config`, one field at a time), the permission rows are the
 * daemon's own report and nothing else, and the record that the guide is over
 * lives beside the config (`finish_setup`), so an existing person with a
 * working grant never lands here uninvited.
 *
 * The illustration column is `setup-art.js`; the support page is
 * `support.js`. This file owns the steps, their copy (`copy.js`) and the
 * footer. */

const S = T.setup;
const STEPS = ["method", "prefs", "access", "ready", "support"];
/* The illustration each step asks `setup-art.js` for; its own name for the
 * behavior page is `behavior`, and the step is called `prefs`. */
const ART_NAME = { method: "typing", prefs: "behavior", access: "permissions", ready: "ready", support: "support" };
let view = null;
let step = 0;
let art = null;
let artKind = "";
let recMessage = "";
let recTimer = 0;
let support = null;
/* "Xem lại hướng dẫn" opened this over Settings (`again=1`): its last page
 * returns there, and the page it came from keeps its scroll and drafts. */
let again = false;
/* Whether this page put the permission banner on screen (and so owes it a
 * `guide_close`). */
let bannerOpen = false;

const $ = (selector, node = document) => node.querySelector(selector);
const $$ = (selector, node = document) => [...node.querySelectorAll(selector)];
const esc = (text) =>
  String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function report(message) {
  try {
    invoke?.("log", { message });
  } catch {
    /* nothing to report to: the page says it itself */
  }
}

/* One line for a failure, replaced each time: the footer keeps its shape, and
 * the control goes back to what is stored (a save that did not land must not
 * look saved). */
function fail(what, error) {
  report(`${what}: ${error}`);
  const said = $("#status");
  if (said) said.textContent = S.failed(what);
}

/* The line is about the attempt that just happened, never the page: anything
 * that works clears it, and so does moving on. */
function clearStatus() {
  const said = $("#status");
  if (said) said.textContent = "";
}

/* ---- saving -------------------------------------------------------------- */
/* One field, written as one field: the same rule as the window, so a change
 * made in the panel or by `gokeysctl` is never undone from here. */
async function persistField(field, value) {
  try {
    const next = await save((config) => {
      const path = field.split(".");
      let target = config;
      for (const key of path.slice(0, -1)) target = target[key];
      target[path[path.length - 1]] = value;
    });
    if (next) view = next;
    clearStatus();
  } catch (error) {
    fail("Lưu cài đặt", error);
  }
  /* Always: the control shows the stored value, whether the save landed or
   * was refused, so nobody acts on a value that is not saved. */
  paintValues();
  paintChords();
}

/* ---- the recorder, shared with the window and the panel ------------------ */
const recorder = createRecorder({
  onHold: (hold) => invoke?.("hold_hotkeys", { hold })?.catch((error) => report(`hold_hotkeys: ${error}`)),
  onChange: () => paintChords(),
  onRefuse: (text) => recNote(text),
  onSave: (packed) => persistField("switch_key_status", withBeep(view?.config?.switch_key_status, packed)),
  onClear: () =>
    persistField("switch_key_status", withBeep(view?.config?.switch_key_status, UNSET_CHORD)),
});

function recNote(text) {
  recMessage = text;
  paintChords();
  clearTimeout(recTimer);
  recTimer = setTimeout(() => {
    recMessage = "";
    paintChords();
  }, 4000);
}

/* ---- the daemon's permission, and nothing else --------------------------- */
function permission() {
  return view?.daemon?.connected ? view.daemon.permission : "unknown";
}

function granted() {
  return permission() === "granted";
}

function partial() {
  return permission() === "partial";
}

/* ---- the pages ----------------------------------------------------------- */
function progress() {
  if (step === STEPS.length - 1) return `<div class="step">${S.optional}</div>`;
  if (step === 3) return `<div class="step ok">${icon("tick")} ${S.done}</div>`;
  const dots = [0, 1, 2].map((n) => `<i class="${n <= step ? "on" : ""}"></i>`).join("");
  return `<div class="step"><span>${S.step(step + 1)}</span><div class="progress">${dots}</div></div>`;
}

/* The one icon set the illustrations already carry, so a page's arrows and its
 * picture cannot disagree about what a tick looks like. */
function icon(name, size = 18) {
  return SetupArt.icon(name, size);
}

function intro(title, detail) {
  return `<div class="intro"><h1 tabindex="-1">${esc(title)}</h1>${detail ? `<p>${esc(detail)}</p>` : ""}</div>`;
}

/* The two typing styles are native radios: a radio group gets the arrow keys
 * and the single Tab stop from the platform, which a row of buttons with
 * `role=radio` only claims to have. The label is the card. */
function choices() {
  const method = view.config.method === "vni" ? "vni" : "telex";
  const sample = (text) => `<small>${esc(text)}</small>`;
  return `<fieldset class="choices" aria-label="${esc(S.pages[0].title)}">${[
    ["telex", "Telex", "tieengs → tiếng"],
    ["vni", "VNI", "tie61ng → tiếng"],
  ]
    .map(
      ([value, name, hint]) =>
        `<label class="choice"><span>${esc(name)}</span><input type="radio" name="setup-method" value="${value}" data-choice="method" data-value="${value}"${
          method === value ? " checked" : ""
        }>${sample(hint)}</label>`,
    )
    .join("")}</fieldset>`;
}

function composer(label = S.typing.label) {
  const vni = view.config.method === "vni";
  const placeholder = vni ? S.typing.placeholderVni : S.typing.placeholderTelex;
  return `<div class="composer"><label for="raw" class="small">${esc(label)}</label>
  <div class="entry"><input id="raw" spellcheck="false" autocomplete="off" maxlength="80" data-tip="${esc(
    S.typing.tip,
  )}" aria-label="${esc(S.typing.label)}" placeholder="${esc(placeholder)}">${icon("arrow")}<output for="raw" aria-live="polite"></output></div></div>`;
}

function prefs() {
  const on = (field) => (view.config[field] ? " checked" : "");
  return `<div class="rows">
  <div class="row chordrow"><span class="name">${esc(S.prefs.shortcut)}</span>
    <button class="hotkey" id="hk-switch" type="button" data-tip="${esc(S.prefs.shortcutTip)}"><span class="keyFace"></span></button></div>
  <p class="recordmsg" id="rec-msg" role="status"></p>
  <div class="row"><span class="name">${esc(S.prefs.tone)}</span><button class="pick" id="pick-tone" type="button"></button></div>
  <label class="row"><span class="name">${esc(S.prefs.memory)}<small>${esc(S.prefs.memoryTip)}</small></span>
    <input type="checkbox" role="switch" data-field="use_smart_switch_key"${on("use_smart_switch_key")}></label>
  <label class="row"><span class="name">${esc(S.prefs.startup)}<small>${esc(S.prefs.startupTip)}</small></span>
    <input type="checkbox" role="switch" data-field="launch_at_login"${on("launch_at_login")}></label>
  </div>`;
}

function accessRow(name, state, className = "") {
  return `<div class="row"><span class="name">${esc(name)}</span><small class="${className}">${state}</small></div>`;
}

function rights() {
  const permissionNow = permission();
  const accessibility =
    permissionNow === "partial"
      ? `<span class="ok">${icon("tick", 16)} ${esc(S.access.granted)}</span>`
      : granted()
        ? `<span class="ok">${icon("tick", 16)} ${esc(S.access.granted)}</span>`
        : permissionNow === "stale-entry"
          ? `<span class="attention">${esc(S.access.stale)}</span>`
          : permissionNow === "revoked-while-running"
            ? `<span class="attention">${esc(S.access.revoked)}</span>`
            : permissionNow === "unknown"
              ? `<small>${esc(S.access.unknown)}</small>`
              : `<small>${esc(S.access.missing)}</small>`;
  const monitoring = granted()
    ? `<small>${esc(partial() ? S.access.needed : S.access.checked)}</small>`
    : partial()
      ? `<small class="attention">${esc(S.access.needed)}</small>`
      : `<small>${esc(S.access.optional)}</small>`;
  return `<div class="rights"><div class="rows">
    ${accessRow(S.access.accessibility, accessibility)}
    ${accessRow(S.access.monitoring, monitoring)}
  </div>${partial() ? `<p class="small">${esc(S.access.partialDetail)}</p>` : ""}
  <details class="help"><summary>${esc(S.access.help)}</summary><p class="small">${esc(S.access.helpDetail)}</p></details></div>`;
}

function ready() {
  const badge = view.config.language === "english" ? "E" : "V";
  const chord = storedChordLabel(view.config.switch_key_status);
  return `${intro(S.pages[3].title, S.ready.hint(chord))}
  <div class="rows">
    <div class="row"><span class="name">${esc(S.ready.menu)}<small>${esc(S.ready.menuDetail)}</small></span><span class="badge">${badge}</span></div>
    <div class="row"><span class="name">${esc(S.ready.method)}</span><small>${esc(label(T.method, view.config.method))}</small></div>
  </div>${composer(S.typing.label)}`;
}

/* What the current page's picture is drawn from. A live render changes these
 * without rebuilding the page, so the art follows the settings it describes. */
function artArgs(kind = STEPS[step]) {
  if (kind === "method") return { method: view.config.method === "vni" ? "vni" : "telex" };
  if (kind === "prefs") {
    return {
      modern_orthography: Boolean(view.config.modern_orthography),
      use_smart_switch_key: Boolean(view.config.use_smart_switch_key),
      launch_at_login: Boolean(view.config.launch_at_login),
    };
  }
  if (kind === "access") return { granted: granted(), monitor: partial() };
  if (kind === "ready") return { vn: view.config.language !== "english" };
  return undefined;
}

function paintArt() {
  const kind = STEPS[step];
  const host = $("#art");
  art?.stop?.();
  art = null;
  if (!host || !SetupArt) return;
  const name = ART_NAME[kind] ?? kind;
  art = SetupArt[name](host, artArgs(kind));
  art?.play?.();
  artKind = kind;
  paintCaption();
}

function paintCaption() {
  const caption = $("#caption");
  if (caption) caption.textContent = captionOf();
}

function captionOf() {
  const chord = storedChordLabel(view.config.switch_key_status);
  if (step === 0) return S.captions.method(view.config.method === "vni" ? "vni" : "telex");
  if (step === 1) return S.captions.prefs(chord);
  if (step === 2) return partial() ? S.captions.partial : S.captions.access;
  if (step === 3) return S.captions.ready;
  return S.captions.support;
}

/* The page's own body, without the head and the footer. */
function body(host) {
  if (step === 0) {
    host.innerHTML = `${intro(S.pages[0].title, S.pages[0].detail)}${choices()}${composer()}`;
    return;
  }
  if (step === 1) {
    host.innerHTML = `${intro(S.pages[1].title, S.pages[1].detail)}${prefs()}`;
    Menu.attach($("#pick-tone"), {
      label: S.prefs.tone,
      options: T.tone.map(([value, label, detail]) => ({ value, label, detail })),
      value: view.config.modern_orthography ? "modern" : "old",
      onChange: (value) => persistField("modern_orthography", value === "modern"),
    });
    paintChords();
    return;
  }
  if (step === 2) {
    const title = partial() ? S.access.partialTitle : S.pages[2].title;
    host.innerHTML = `${intro(title, S.pages[2].detail)}${rights()}`;
    return;
  }
  if (step === 3) {
    host.innerHTML = ready();
    return;
  }
  /* Optional support: ui-kit's page owns its own rows and links. */
  host.innerHTML = "";
  if (window.Support) {
    support = Support.mount(host);
    support.play?.();
  }
}

function paintPage() {
  const host = $("#page");
  support?.stop?.();
  support = null;
  $("#setup").dataset.page = STEPS[step];
  body(host);
  paintFoot();
  paintArt();
  paintValues();
  $("#progress").innerHTML = progress();
  /* What the permission rows said when the page was drawn: a grant that
   * arrives here, or one that is taken away after, is a change to redraw. */
  painted = permissionSignature();
}

function permissionSignature() {
  return JSON.stringify([view.daemon.connected, view.daemon.permission]);
}

/* The system banner belongs to the permissions step: once the person is off
 * it, the banner goes, or it floats over the next app they use. Only the
 * banner this page opened is closed — the guide may be running beside one the
 * person opened from elsewhere. */
function closeBanner() {
  if (!bannerOpen) return;
  bannerOpen = false;
  invoke?.("guide_close")
    ?.then(() => clearStatus())
    ?.catch?.(() => {});
}

function paintFoot() {
  const foot = $("#foot");
  const said = foot.querySelector("#status");
  foot.innerHTML = "";
  if (said) foot.append(said);
  const back = `<button type="button" class="quiet" data-do="prev">${icon("left", 16)} ${esc(S.back)}</button>`;
  const next = `<button type="button" class="primary" data-do="next">${esc(S.next)} ${icon("arrow", 16)}</button>`;
  const add = (html) => foot.insertAdjacentHTML("beforeend", html);
  if (step === 0) {
    add(`<button type="button" class="quiet" data-do="skip">${esc(S.skip)}</button>${next}`);
  } else if (step === 1) {
    add(`${back}${next}`);
  } else if (step === 2) {
    const primary = granted()
      ? next
      : `<button type="button" class="primary" data-do="open-settings">${esc(S.access.open)} ${icon("up", 15)}</button>`;
    /* "Lúc khác" is for the state that has no way forward yet; once the grant
     * is there it would only be a second way to do the same thing. */
    const later = granted() ? "" : `<button type="button" class="quiet" data-do="skip">${esc(S.later)}</button>`;
    add(`${back}${later}${primary}`);
  } else if (step === 3) {
    add(`<button type="button" class="quiet" data-do="settings">${esc(S.settings)}</button>${next}`);
  } else {
    /* Both endings go to Settings; a guide opened over it says so, and a
     * first run's last step only needs to be finished. */
    const primary = `<button type="button" class="primary" data-do="finish">${esc(
      again ? S.backToSettings : S.finish,
    )} ${icon(again ? "left" : "arrow", 16)}</button>`;
    add(`${back}${primary}`);
    foot.classList.add("supportFoot");
  }
  if (step !== STEPS.length - 1) foot.classList.remove("supportFoot");
}

function paintChords() {
  const button = $("#hk-switch");
  if (!button) return;
  const active = recorder.active;
  const labelValue = active ? recorder.label : storedChordLabel(view.config.switch_key_status);
  const shown = labelValue === "chưa đặt" && !active ? T.record.unset : labelValue;
  button.querySelector(".keyFace").textContent = shown;
  button.classList.toggle("listening", active);
  button.setAttribute("aria-label", `${S.prefs.shortcut}: ${labelValue}`);
  const message = $("#rec-msg");
  if (message) {
    const said = recMessage || (active ? `${T.record.recording} ${T.record.hint}` : "");
    message.textContent = said;
  }
}

/* Values a live render can change under the person's hands: a grant arriving
 * from the daemon, a chord recorded in the panel, a method changed elsewhere. */
function paintValues() {
  /* Tone and method are menuless here: the tone is a picker, the method the two
   * choice cards. */
  const wanted = view.config.method === "vni" ? "vni" : "telex";
  for (const radio of $$("input[name=setup-method]")) {
    if (radio.checked !== (radio.value === wanted)) radio.checked = radio.value === wanted;
  }
  for (const box of $$("input[data-field]")) {
    box.checked = Boolean(view.config[box.dataset.field]);
  }
  /* The hint inside the field names the current method's keys, so switching
   * VNI/Telex anywhere (here, the panel, `gokeysctl`) changes what it says. */
  const typing = $("#raw");
  if (typing) {
    const vni = view.config.method === "vni";
    typing.placeholder = vni ? S.typing.placeholderVni : S.typing.placeholderTelex;
  }
  /* The picture says what the settings say: the accent, the remembered mode
   * and the power badge change where they stand, and a new typing method is a
   * new set of keys. `update` keeps the nodes, so its transitions can run. */
  art?.update?.(artArgs());
  paintCaption();
  const tone = $("#pick-tone");
  if (tone) {
    const value = view.config.modern_orthography ? "modern" : "old";
    const option = T.tone.find(([key]) => key === value);
    tone.textContent = option ? option[1] : "";
    tone.setAttribute("data-tip", option ? option[2] || option[1] : S.prefs.tone);
    Menu.set(tone, {
      label: S.prefs.tone,
      options: T.tone.map(([key, text, detail]) => ({ value: key, label: text, detail })),
      value,
      onChange: (next) => persistField("modern_orthography", next === "modern"),
    });
  }
  paintChords();
}

/* ---- typing through the real engine ------------------------------------- */
async function runTyping() {
  const input = $("#raw");
  const out = $("output[for=raw]");
  if (!input || !out) return;
  const text = input.value;
  try {
    const typed = await invoke("type_text", { text });
    if (input.value !== text) return; // a later keystroke won
    out.textContent = typed?.output ?? "";
  } catch (error) {
    report(`type_text: ${error}`);
  }
}

/* ---- the flow ------------------------------------------------------------ */
function go(next) {
  const target = Math.max(0, Math.min(STEPS.length - 1, next));
  if (target === step) return;
  /* A shortcut still recording must let go of the engine's chords: a page that
   * leaves with the hold on keeps taking keys. */
  closeBanner();
  recorder.blur();
  clearStatus();
  step = target;
  paintPage();
  const heading = $("#page h1");
  if (heading) heading.focus({ preventScroll: true });
  window.scrollTo(0, 0);
}

/* Leaving for Settings is one call: Rust records the guide as done, hides the
 * banner and shows `index.html` in this same webview. The page never navigates
 * itself, so a failed command says so here instead of leaving a blank sheet. */
function finishNow() {
  recorder.blur();
  closeBanner();
  invoke("leave_setup").catch((error) => fail("Đóng hướng dẫn", error));
}

function openSettingsPage() {
  /* daemon-host's banner opens the exact pane, offers goKeys.app as a real
   * file drag and turns into "Quay lại goKeys" when the grant arrives; it
   * never touches System Settings itself (`src/app/guide.rs`). */
  recorder.blur();
  invoke("guide_open")
    .then(() => {
      bannerOpen = true;
      clearStatus();
      art?.play?.();
    })
    .catch((error) => fail("Mở hướng dẫn cấp quyền", error));
}

/* ---- events -------------------------------------------------------------- */
document.addEventListener("click", (event) => {
  const choice = event.target.closest(".choice");
  if (choice) {
    const radio = choice.querySelector("input");
    if (!radio) return;
    persistField("method", radio.value).then(() => runTyping());
    return;
  }
  const hotkey = event.target.closest("#hk-switch");
  if (hotkey) {
    if (recorder.active) recorder.cancel();
    else {
      recMessage = "";
      recorder.start("switch_key_status");
    }
    paintChords();
    return;
  }
  const action = event.target.closest("[data-do]");
  if (!action) return;
  const what = action.dataset.do;
  if (what === "next") {
    /* Reaching Ready is the guide's own job done; support afterwards is
     * optional, and leaving it must not bring the guide back. */
    if (step === 2) {
      if (!granted()) return openSettingsPage();
      recordDone();
    }
    if (step === 3) recordDone();
    go(step + 1);
  } else if (what === "prev") go(step - 1);
  else if (what === "skip" || what === "settings" || what === "finish") finishNow();
  else if (what === "open-settings") openSettingsPage();
});

/* Reaching Ready records the guide as done: support afterwards is optional,
 * and closing the window there must not bring it back. */
function recordDone() {
  invoke?.("finish_setup")?.catch((error) => report(`finish_setup: ${error}`));
}

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.keyCode === 229) return;
  if (recorder.active) recorder.cancel();
});
document.addEventListener("keyup", (event) => {
  if (recorder.keyup(event)) event.preventDefault();
});
document.addEventListener("keydown", (event) => {
  if (recorder.keydown(event)) event.preventDefault();
});
window.addEventListener("blur", () => recorder.blur());

document.addEventListener("input", (event) => {
  if (event.target.id === "raw") runTyping();
});

document.addEventListener("change", (event) => {
  const box = event.target;
  if (box.matches("input[type=checkbox][data-field]")) persistField(box.dataset.field, box.checked);
});

/* ---- boot ---------------------------------------------------------------- */
let painted = "";
function paintFromView() {
  paintValues();
  /* The permission may have just arrived from macOS. Only rebuild the access
   * page when what it says changed: a poll under a focused button or an open
   * menu must not move either. */
  const now = JSON.stringify([view.daemon.connected, view.daemon.permission]);
  if (step === 2 && now !== painted) {
    painted = now;
    const active = document.activeElement;
    /* A grant that changes the footer takes its button with it: "Tiếp tục"
     * takes the focus where "Mở Cài đặt hệ thống" was, or the page would leave
     * the person on the body with nothing to press. Anywhere else keeps its
     * own focus. */
    const was = active?.dataset?.do ?? active?.id ?? "";
    paintPage();
    const target =
      was === "open-settings" || was === "skip"
        ? $("#foot [data-do=next], #foot [data-do=finish]")
        : was
          ? $(`[data-do="${was}"], #${was}`)
          : null;
    /* The button the person was on may be gone (a grant changed the footer):
     * the page's own forward button, else the first one there, takes the
     * focus — never the body. */
    const forward = $("#foot .primary") ?? $("#foot button");
    (target ?? forward)?.focus({ preventScroll: true });
  }
}

async function boot() {
  if (!invoke) {
    document.body.textContent = "Trang này cần Tauri: chạy scripts/run-ui.sh.";
    return;
  }
  try {
    view = await invoke("view");
  } catch (error) {
    report(`view: ${error}`);
    return;
  }
  const query = new URLSearchParams(location.search);
  const wanted = query.get("screen");
  again = query.get("again") === "1";
  step = Math.max(0, STEPS.indexOf(wanted));
  painted = permissionSignature();
  paintPage();
  const heading = $("#page h1");
  if (heading) heading.focus({ preventScroll: true });
  document.fonts?.ready.then(paintArt);
  try {
    await TAURI.event.listen("gokeys://view", (event) => {
      view = event.payload;
      paintFromView();
    });
  } catch (error) {
    report(`listen: ${error}`);
  }
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") recorder.blur();
  });
}

boot();
