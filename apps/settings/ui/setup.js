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
/* Whether this page opened System Settings. The one move of the permission the
 * page can know by itself: nothing else on that page reports back. */
let opened = false;
/* What `guide_state` last said: the installed bundle, and whether a System
 * Settings window is on screen beside us. Polled only while the permission step
 * is open (`startGuidePoll`). */
let guide = null;
/* The window has been on screen at least once, and how many polls in a row have
 * said it is gone. `settings_open` is debounced by about a second, so one miss
 * is a pane change and two are a closed window. */
let settingsSeen = false;
let settingsMisses = 0;
/* The daemon's follower ticks `settings_open` only while the banner exists; its
 * answer is frozen the moment the banner goes. This flag is the right to ask. */
let followerLive = false;
let guideTimer = 0;
let downTimer = 0;
/* The sentence this page wrote about starting goKeys, so a later connection
 * clears its own line and nothing else. */
let downSaid = "";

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

/* The three moves the grant takes, on the page itself: open the pane, drag
 * goKeys into the list, turn its switch on. Opening is the only one this page
 * can know. The daemon reports the grant, and a grant cannot say whether the
 * tile was dragged or the switch flipped, so the other two are ticked by the
 * grant and never by a guess.
 *
 * The steps carry the status too: the move the person is on names its pane and
 * says what is happening there, which is how the page says which grant is
 * missing without a second list of rows under the moves. */
const WAY = ["open", "drag", "switch"];

/* A System Settings window is beside goKeys right now. */
function waiting() {
  return Boolean(settingsSeen && guide?.settings_open === true);
}

/* It was beside us and is gone again, with a grant still missing: the moment the
 * closed window is a fact, not the moment the person leaves. */
function settingsLeft() {
  return Boolean(settingsSeen && settingsMisses >= 2);
}

function wayStates() {
  /* Nothing can be done while goKeys is not running: no move is the next one. */
  if (!view.daemon.connected) return { open: "todo", drag: "todo", switch: "todo" };
  if (granted()) return { open: "done", drag: "done", switch: "done" };
  /* An OLD goKeys entry in Giám sát đầu vào blocks the letters while
   * Accessibility is on: the first two moves are done, and the third is the
   * removal of that entry. */
  if (partial()) return { open: "done", drag: "done", switch: "current" };
  const sent = opened || settingsSeen;
  return { open: sent ? "done" : "current", drag: sent ? "current" : "todo", switch: "todo" };
}

function way() {
  const states = wayStates();
  return `<ol class="way">${WAY.map((key, index) => {
    const state = states[key];
    const words = key === "switch" && partial() ? S.access.way.removeOld : S.access.way[key];
    /* The move the person is on says what is happening: while System Settings
     * is beside goKeys, that is the wait itself, not an instruction, and the
     * partial wait is for a removal. */
    const detail =
      state === "current" && waiting()
        ? partial()
          ? S.access.waitingRemove
          : S.access.waiting
        : words.detail;
    return `<li class="waypoint" data-way="${key}" data-state="${state}"${
      state === "current" ? ' aria-current="step"' : ""
    }><span class="mark">${state === "done" ? icon("tick", 16) : index + 1}</span><span class="waytext"><b>${esc(
      words.label,
    )}</b><small>${esc(detail)}</small></span></li>`;
  }).join("")}</ol>`;
}

/* Why the grant is not here, and the one plain way out of that state: a stale
 * entry, a switch turned off again, a daemon that is not running, no installed
 * bundle to drag. No state is a dead end and none of them names TCC. */
function trouble() {
  const now = permission();
  if (!view.daemon.connected) {
    return { title: S.access.downTitle, text: S.access.downDetail, do: "start", action: S.access.start };
  }
  if (now === "stale-entry") {
    return { title: S.access.staleTitle, text: S.access.staleDetail, do: "open-settings" };
  }
  if (now === "revoked-while-running") {
    return { title: S.access.revokedTitle, text: S.access.revokedDetail, do: "open-settings" };
  }
  /* A removal is not an addition: with a partial grant the old entry is the
   * thing to take out, so the no-bundle card (which asks for +) never wins. */
  if (guide?.installed === false && !partial()) {
    return { title: S.access.noBundleTitle, text: S.access.noBundleDetail, do: "open-settings" };
  }
  /* The window was open beside goKeys and is closed again with no grant: the
   * likeliest reason is that the tile never landed in the list. The + button is
   * the other way in, and it is a way out of a refused drag as well. While the
   * window is still there this is only a wait, never an error. */
  if (settingsLeft() && !granted() && !partial()) {
    return { title: S.access.missingTitle, text: S.access.missingList, do: "open-settings" };
  }
  return null;
}

/* Under the moves: the one thing that went wrong, or the one doubt the person
 * may still have. The way out is always the footer's single forward button, so
 * the card never carries a second one. */
function permissions() {
  const card = trouble();
  /* The banner cannot take the keyboard, so the way back to the drop picture is
   * here while the window is open and the drop has not landed. With a card on
   * screen the footer's one button already does it. */
  const again =
    !card && (opened || settingsSeen) && !granted() && !partial()
      ? `<button type="button" class="quiet" data-do="again">${esc(S.access.again)}</button>`
      : "";
  const tail = card
    ? `<div class="missing" role="status"><div class="missingtext"><div><p class="warningtitle">${esc(
        card.title,
      )}</p><p>${esc(card.text)}</p></div></div></div>`
    : `<details class="help"><summary>${esc(S.access.help)}</summary><p class="small">${esc(
        S.access.helpDetail,
      )}</p></details>`;
  /* No note for the partial grant: the title and the third move already name
   * the old entry and the "–" that removes it. */
  return `<div class="rights">${again}${tail}</div>`;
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
  /* The picture of the permission follows the person's own progress: the drop
   * first, then the switch, once the pane has been opened. */
  if (kind === "access") {
    /* The picture and the moves say the same thing: while the drop is the open
     * move, the drawing points at the list the tile goes into. The switch in
     * that drawing is off, because turning it on is the move after it. With a
     * partial grant the drawing is the old entry and the "–" that removes it. */
    return { granted: granted(), monitor: partial(), phase: partial() ? "remove" : "drag" };
  }
  if (kind === "ready") return { vn: view.config.language !== "english" };
  return undefined;
}

function paintArt() {
  const kind = STEPS[step];
  const host = $("#art");
  art?.stop?.();
  art = null;
  if (!host || !SetupArt) return;
  /* While the Accessibility grant is missing the picture is the place it is
   * granted — the list, the tile, the switch. Once it lands it is the lock that
   * opens, so the last thing on the page is the grant itself. */
  /* The permission is drawn as the pane it is given in until the grant lands,
   * and with a partial grant it is the old entry that has to be removed. */
  const name = kind === "access" && !granted() ? "system" : ART_NAME[kind] ?? kind;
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
    host.innerHTML = `${intro(title, S.pages[2].detail)}${way()}${permissions()}`;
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
  /* What the permission step said when it was drawn: a grant, a start or a
   * System Settings window beside us is a change to redraw. */
  painted = accessSignature();
  /* The daemon is asked where the System Settings window is only while the
   * banner is there to keep the answer alive (`again=1` at boot is the guide
   * opened over Settings, so the banner is up then too). */
  if (step === 2 && (bannerOpen || followerLive)) startGuidePoll();
  else if (step !== 2) stopGuidePoll();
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
    const card = trouble();
    /* One way out per state, and it is the same button: the card names the
     * state, this carries the move. With no daemon running nothing in System
     * Settings can help yet, so the button starts goKeys itself. */
    const primary = granted()
      ? next
      : card?.do === "start"
        ? `<button type="button" class="primary" data-do="start">${esc(S.access.start)} ${icon("arrow", 15)}</button>`
        : `<button type="button" class="primary" data-do="open-settings">${esc(
            partial() ? S.access.openMonitor : card?.action ?? (opened || settingsSeen ? S.access.reopen : S.access.open),
          )} ${icon("up", 15)}</button>`;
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
  stopDown();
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
  stopDown();
  invoke("leave_setup").catch((error) => fail("Đóng hướng dẫn", error));
}

function openSettingsPage() {
  /* daemon-host's banner opens the exact pane, offers goKeys.app as a real
   * file drag and turns into "Quay lại goKeys" when the grant arrives; it
   * never touches System Settings itself (`src/app/guide.rs`). The report says
   * whether there is a bundle to drag, which is the one thing the page cannot
   * see for itself. */
  recorder.blur();
  invoke("guide_open")
    .then((report) => {
      bannerOpen = true;
      followerLive = true;
      opened = true;
      if (report) guide = report;
      clearStatus();
      /* From here the daemon is asked where the window is, once a second. */
      startGuidePoll();
      /* The pane is open now: the sub-steps and the picture say so, and the
       * button that stays behind says it can be opened again. */
      paintStep();
    })
    .catch((error) => fail("Mở hướng dẫn cấp quyền", error));
}

/* "Bật goKeys": the daemon's own command, the same one the panel and Settings
 * use, and the only thing on this page that can start it. The page then follows
 * the live view; if goKeys still is not running seconds later the status line
 * says the next thing to try, in one plain sentence. */
function startGoKeys() {
  clearStatus();
  invoke("retry_daemon")
    .then(() => {
      downSaid = S.access.starting;
      said(downSaid);
      if (downTimer) window.clearTimeout(downTimer);
      downTimer = window.setTimeout(() => {
        downTimer = 0;
        if (view?.daemon?.connected) return;
        downSaid = S.access.stillDown;
        said(downSaid);
      }, 6000);
    })
    .catch((error) => fail(S.access.start, error));
}

/* The line this page wrote about starting goKeys belongs to the permission
 * step: leaving the step takes the timer and the sentence with it. */
function stopDown() {
  if (downTimer) window.clearTimeout(downTimer);
  downTimer = 0;
  downSaid = "";
}

/* The one line under the page: a sentence the page has to say, not a failure. */
function said(text) {
  const line = $("#status");
  if (line) line.textContent = text;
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
  } else if (what === "prev") {
    /* The support page's code view is one step deeper than the page: "Quay lại"
     * comes back to the list before it leaves the guide. */
    if (support?.inQr?.()) support.back();
    else go(step - 1);
  }
  else if (what === "skip" || what === "settings" || what === "finish") finishNow();
  else if (what === "open-settings") openSettingsPage();
  else if (what === "again") openSettingsPage();
  else if (what === "start") startGoKeys();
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

/* Everything the permission step draws from that is not the config: the
 * daemon's report, what this page has already done, and whether a System
 * Settings window is beside us. */
function accessSignature() {
  return JSON.stringify([
    view.daemon.connected,
    view.daemon.permission,
    opened,
    settingsSeen,
    Math.min(settingsMisses, 2),
    guide?.settings_open === true,
    guide?.installed ?? null,
  ]);
}

/* Rebuild the permission step where it stands, keeping the person on the
 * button they were on: a grant that changes the footer takes its button with
 * it, and "Tiếp tục" takes the focus where "Mở Cài đặt hệ thống" was. */
/* Rebuild the permission step and put back what the person had: the help they
 * opened (a window opening or closing under them must not close the answer they
 * are reading), the focus inside it, or the button they were on. */
function paintStep() {
  const active = document.activeElement;
  const was = active?.dataset?.do ?? active?.id ?? "";
  const help = $(".rights details.help");
  const helpOpen = Boolean(help?.open);
  const helpFocused = Boolean(help && active && help.contains(active));
  painted = accessSignature();
  paintPage();
  const rebuilt = $(".rights details.help");
  if (rebuilt && helpOpen) rebuilt.open = true;
  if (rebuilt && helpFocused) {
    rebuilt.querySelector("summary")?.focus({ preventScroll: true });
    return;
  }
  const target =
    was === "open-settings" || was === "skip" || was === "start"
      ? $("#foot .primary")
      : was
        ? $(`[data-do="${was}"], #${was}`)
        : null;
  const forward = $("#foot .primary") ?? $("#foot button");
  (target ?? forward)?.focus({ preventScroll: true });
}

function repaintStep() {
  paintStep();
}

function paintFromView() {
  paintValues();
  if (view?.daemon?.connected) {
    /* goKeys answers again: whatever this page said about starting it is done,
     * whether the six-second line had fired or not. */
    if (downTimer) {
      window.clearTimeout(downTimer);
      downTimer = 0;
    }
    if (downSaid) {
      downSaid = "";
      said("");
    }
  }
  /* The permission may have just arrived from macOS, or goKeys may have
   * started. Only rebuild the step when what it says changed: a poll under a
   * focused button or an open menu must not move either. */
  if (step === 2 && accessSignature() !== painted) repaintStep();
}

/* The banner went away: the daemon's follower stops with it, so its
 * `settings_open` is frozen from here on. The page stops trusting it and treats
 * the window as gone — the person closed the banner with no grant, which is the
 * one thing that is certainly true. */
function guideClosed() {
  bannerOpen = false;
  followerLive = false;
  stopGuidePoll();
  if (guide) guide = { ...guide, settings_open: false };
  if (settingsSeen) settingsMisses = 2;
  if (step === 2) paintStep();
}

/* `guide_state` is the only thing that can say a System Settings window is on
 * screen. It is polled while the permission step is open, and never elsewhere:
 * a page with no step to update must not keep a timer on the daemon. */
function startGuidePoll() {
  stopGuidePoll();
  guideTimer = window.setInterval(pollGuide, 1000);
}

function stopGuidePoll() {
  if (guideTimer) window.clearInterval(guideTimer);
  guideTimer = 0;
}

function pollGuide() {
  if (step !== 2 || !invoke) return stopGuidePoll();
  invoke("guide_state")
    ?.then((report) => {
      if (!report) return;
      const was = accessSignature();
      guide = report;
      if (report.settings_open === true) {
        settingsSeen = true;
        settingsMisses = 0;
      } else if (settingsSeen) {
        /* The daemon debounces the field by about a second, so one miss is a
         * pane change and two in a row are a closed window. */
        settingsMisses = Math.min(settingsMisses + 1, 2);
      }
      if (accessSignature() !== was) repaintStep();
    })
    /* A refusal is one answer, not the end of the question: the next tick asks
     * again, or a window that opened after it would never be seen. */
    ?.catch((error) => report(`guide_state: ${error}`));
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
  /* The guide opened this page over Settings: its banner is up, so the daemon
   * is already ticking the window's presence. */
  followerLive = again;
  step = Math.max(0, STEPS.indexOf(wanted));
  painted = accessSignature();
  paintPage();
  const heading = $("#page h1");
  if (heading) heading.focus({ preventScroll: true });
  document.fonts?.ready.then(paintArt);
  try {
    await TAURI.event.listen("gokeys://view", (event) => {
      view = event.payload;
      paintFromView();
    });
    await TAURI.event.listen("gokeys://guide_closed", () => guideClosed());
  } catch (error) {
    report(`listen: ${error}`);
  }
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") recorder.blur();
  });
}

boot();
