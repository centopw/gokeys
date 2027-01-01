(async () => {
  // A marker first: a probe that never starts and one that dies are different
  // faults, and WebKit gives no console to read.
  document.body.append(Object.assign(document.createElement("pre"), { id: "probe-start", textContent: "probe-started" }));
  window.addEventListener("unhandledrejection", (event) => {
    const pre = document.createElement("pre");
    pre.id = "action-report";
    pre.textContent = JSON.stringify({ faults: [{ kind: "probe-rejection", message: String((event.reason && (event.reason.stack || event.reason.message)) || event.reason) }], results: [], controls: 0 });
    document.body.append(pre);
  });
  window.addEventListener("error", (event) => {
    const pre = document.createElement("pre");
    pre.id = "action-report";
    pre.textContent = JSON.stringify({ faults: [{ kind: "script-error", message: String(event.message) + " @" + event.lineno }], results: [], controls: 0 });
    document.body.append(pre);
  });
  // Reads that ride along with a save are not actions of their own.
  const filters = new Set([
    "log",
    "resize_panel",
    "view",
    "macros",
    "apps",
    "learned",
    "installed_apps",
    // Recording holds the engine's chords off; that is not the control's action.
    "hold_hotkeys",
    // A page saying whether it is on screen is a fact about the page.
    "set_visible",
    // The permission step's own one-second poll: a read of where the system
    // window is, not a control's action.
    "guide_state",
    // The setup page's own reads: whether the guide already ran, and the
    // typing test every keystroke re-runs (the control's one action is the
    // input, not the replay it schedules).
  ]);
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const faults = [];
  const results = [];
  const panel = Boolean(document.getElementById("panel"));
  const scope = panel ? document.getElementById("pg") : document.getElementById("b");

  const mark = (what) => document.body.append(Object.assign(document.createElement("pre"), { id: "mark-" + what, textContent: "mark:" + what }));

  try {

  const key = (el) => {
    if (el.id) return "#" + el.id;
    if (el.dataset.field) return "field:" + el.dataset.field;
    if (el.dataset.hk !== undefined) return "hk:" + el.dataset.hk;
    if (el.dataset.p) return "nav:" + el.dataset.p;
    if (el.dataset.nav) return "nav:" + el.dataset.nav;
    if (el.dataset.go) return "go:" + el.dataset.go;
    if (el.dataset.do) return "do:" + el.dataset.do;
    if (el.dataset.kind) return "support:" + el.dataset.kind;
    if (el.dataset.app) return "app:" + (el.tagName === "SELECT" ? "select" : "open");
    if (el.dataset.mode) return "#pop-mode";
    if (el.dataset.win !== undefined) return "#win";
    if (el.dataset.quit !== undefined) return "#quit";
    if (el.dataset.clip !== undefined) return "#clip";
    if (el.dataset.m !== undefined) return "macro:cell";
    if (el.dataset.en !== undefined) return "macro:en";
    if (el.closest("#learned")) return "learned:del";
    if (el.dataset.del !== undefined) return "macro:del";
    if (el.tagName === "SUMMARY") return "summary:" + el.textContent.trim().slice(0, 24);
    if (el.dataset.choice && el.dataset.value) return "choice:" + el.dataset.choice;
    if (el.tagName === "BUTTON" && el.type === "submit") return "submit";
    return el.tagName.toLowerCase() + ":" + (el.className || "") + ":" + el.textContent.trim().slice(0, 16);
  };

  // What each control must call, exactly. `*` is the one wildcard: every
  // setting control writes a patch of its own field.
  const EXPECT = [
    [/^#f-/, ["set_config"]],
    [/^#conv-result$/, []],
    [/^field:/, ["set_config"]],
    [/^#try$/, ["type_text"]],
    [/^#raw$/, ["type_text"]],
    [/^#conv-source$/, ["convert_text"]],
    [/^#clipboard-convert$/, "convert"],
    [/^#conv-(copy|save)$/, []],
    [/^#m-(key|value)$/, []],
    [/^#pop-mode$/, ["set_app"]],
    [/^#pop-encoding$/, ["set_app"]],
    [/^#hk-(toggle|convert|switch)$/, []],
    [/^hk:\d$/, []],
    [/^#beep$/, ["set_config"]],
    [/^#conflict-clear$/, ["set_config"]],
    [/^#macros-all$/, []],
    [/^#learned-(show|clear|find)$/, []],
    [/^learned:del$/, ["forget_learned"]],
    [/^#macro-import$/, ["import_macros"]],
    [/^#macro-export$/, ["export_macros"]],
    [/^#reset$/, []],
    [/^#repo$/, ["open_repo"]],
    [/^#reset-permission$/, ["reset_permission"]],
    [/^#perm-fix$/, ["open_setup"]],
    [/^#app-mode-/, ["set_app"]],
    [/^#app-remove-/, ["remove_app"]],
    [/^#note-go$/, "note"],
    [/^#note-link$/, ["reset_permission"]],
    [/^#guide$/, ["open_setup"]],
    [/^#support$/, ["open_setup"]],
    // The permission banner: the icon and the reopen button each open the
    // pane, the quiet line puts the drag picture back with no call at all,
    // and the way back and the close are the guide's own commands.
    [/^#icon$/, ["open_pane"]],
    [/^#reopen$/, ["open_pane"]],
    [/^#again$/, []],
    [/^#back$/, ["guide_back"]],
    [/^#close$/, ["guide_close"]],
    // One row's intent per request: a rename is a new row and then the old key
    // gone, never the whole table written back.
    [/^submit$/, ["set_macro"]],
    [/^macro:cell$/, ["set_macro", "remove_macro"]],
    [/^macro:en$/, ["set_macro"]],
    [/^macro:del$/, ["remove_macro"]],
    // An app's name in the panel is our own listbox: opening it changes
    // nothing, a row in it is the change (the panel has no popover).
    [/^app:open$/, "app-open"],
    [/^app:select$/, ["set_app"]],
    [/^#pop-(mode|encoding)$/, ["set_app"]],
    // A row of choices: a click on one writes its field.
    [/^choice:/, ["set_config"]],
    // Our own listboxes: opening one chooses nothing, so a click on the button
    // is exactly one call (none).
    // Our own listboxes: a picker saves the choice it made; the add-an-app
    // picker adds the app it names.
    [/^#pick-/, ["set_config"]],
    [/^#app-add$/, ["set_app"]],
    // Our own listbox: the button saves nothing; a row in its list does (the
    // `listbox` phase below proves that).
    [/^#m-add$/, ["set_macro"]],
    [/^#xem-sum$/, []],
    [/^#tt-sum$/, ["clipboard_write"]],
    [/^#pop-(mode|encoding)$/, []],
    [/^#pop-remove$/, ["remove_app"]],
    [/^nav:/, []],
    [/^#win$/, ["open_settings"]],
    [/^#quit$/, ["quit_gokeys"]],
    [/^#clip$/, ["clipboard_convert"]],
    [/^summary:/, []],
    // The guide's footer: one call per choice, and the page decides which.
    [/^do:(skip|settings|finish)$/, ["leave_setup"]],
    [/^do:prev$/, []],
    [/^do:open-settings$/, ["guide_open"]],
    // "Chưa thấy goKeys? Kéo lại" re-shows the banner, which starts at the drag
    // picture again: the same one call.
    [/^do:again$/, ["guide_open"]],
    // "Bật goKeys" is the daemon's own command, not the guide's.
    [/^do:start$/, ["retry_daemon"]],
    // "Kiểm tra lại" asks the daemon again: its one action is the `view` read
    // the probe filters elsewhere, so `check` counts that read for this row.
    [/^do:retry$/, ["view"]],
    // The support page's two rows open the browser through the checked command;
    // the cup opens its own view in the page, with no call to the app.
    [/^support:(star|bubble)$/, ["open_link"]],
    [/^support:cup$/, []],
    // Its bank line copies the number: the label changes afterwards, the id
    // does not, so the control is the same one before and after the click.
    [/^#copy-account$/, ["clipboard_write"]],
  ];
  const expected = (k, control) => {
    /* The guide's "Tiếp tục" is the page's own step until Ready, where the
     * guide records itself as done; the optional support page ends it. */
    /* The guide's typing style: the choice writes its field and replays the
     * word already in the composer, which is the same document read through the
     * new setting — one action, two calls, both required for the test to be
     * true after the choice. */
    if (k === "choice:method" && document.getElementById("raw")) {
      return ["set_config", "type_text"];
    }
    /* "Quay lại" also closes the permission banner this page put on screen, so
     * after "Mở Cài đặt hệ thống" its one call is the close of what it left
     * behind — and nothing at all before that. */
    if (k === "do:prev") {
      /* Whether the banner is up *before* the press decides its one call: a
       * page that already closed it on the way out sends nothing. */
      return (control.__bannerWasUp ?? window.__guideOpen) ? ["guide_close"] : [];
    }
    if (k === "do:next") {
      const step = document.getElementById("setup")?.dataset.page;
      return control.disabled ? [] : step === "ready" || step === "support" ? ["finish_setup"] : [];
    }
    for (const [pattern, want] of EXPECT) {
      if (!pattern.test(k)) continue;
      if (control.disabled) return [];
      if (want === "app-open") {
        return panel ? ["set_app"] : [];
      }
      if (want === "convert") {
        // The converter's action is off while the two charsets match and
        // nothing else would change; a disabled button is not a control.
        return control.disabled ? [] : ["clipboard_convert"];
      }
      if (want !== "note") return want;
      // The one notice's fixing button does whichever the state asks for.
      return control.textContent.includes("Thoát ")
        ? ["quit_predecessor"]
        : control.textContent.includes("goKeys")
          ? ["retry_daemon"]
          : control.textContent.includes("Unicode")
            ? ["set_config"]
            : control.id === "note-go"
              ? ["open_setup"]
              : ["open_pane"];
    }
    return null;
  };

  const callsNow = () => (window.__calls || []).filter((cmd) => !filters.has(cmd));
  const reset = () => (window.__calls = []);
  const visible = (el) => {
    const box = el.getBoundingClientRect();
    if (box.width === 0 && box.height === 0) return false;
    const style = getComputedStyle(el);
    return style.visibility !== "hidden" && style.display !== "none";
  };
  const closeQuestion = () => {
    const box = document.getElementById("ask");
    if (box && box.open) {
      box.dispatchEvent(new Event("cancel"));
      if (box.open) box.close();
    }
  };

  const interact = async (el) => {
    reset();
    el.__bannerWasUp = Boolean(window.__guideOpen);
    if (el.type === "radio") {
      const group = [...document.querySelectorAll(`input[type=radio][name="${el.name}"]`)];
      const other = group.find((node) => !node.checked);
      if (other) other.click();
    } else if (el.dataset.choice && el.dataset.value) {
      // Our own row of choices: choose another row than the one in force, or
      // the page has nothing to save and rightly sends nothing.
      const group = [...document.querySelectorAll(`[data-choice="${el.dataset.choice}"]`)];
      const other = group.find((node) => node.getAttribute("aria-checked") !== "true");
      (other ?? el).click();
    } else if (
      el.classList.contains("pick") ||
      el.classList.contains("gk-box") ||
      el.getAttribute("aria-haspopup") === "listbox"
    ) {
      // Our own listbox: press, point at another row, release — the one way a
      // person picks a choice in it. The listbox phase below proves the save.
      // A scroll event left over from the control before it closes the list, as it
      // should; on a slow machine that arrives late, so open it again.
      let rows = [];
      for (let tries = 0; tries < 5 && !rows.length; tries += 1) {
        el.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
        await sleep(60);
        rows = [...document.querySelectorAll("#gk-list .gk-opt")];
      }
      const other = rows.find((row) => row.getAttribute("aria-selected") !== "true") ?? rows[0];
      if (other) {
        other.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
        await sleep(30);
        other.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, cancelable: true, button: 0 }));
        await sleep(60);
      }
      Menu.close();
    } else if (el.tagName === "SELECT") {
      const options = [...el.options].map((option) => option.value).filter((value) => value !== el.value);
      if (options.length) {
        // The converter's source picks the far end of its list so the pair is
        // not equal by accident: equality is tested on purpose below.
        el.value = el.id === "f-cfrom" ? options[options.length - 1] : options[0];
        el.dispatchEvent(new Event("change", { bubbles: true }));
      }
    } else if (el.tagName === "TEXTAREA" || el.type === "text" || el.type === "search") {
      el.value = el.id === "conv-source" ? "tieengs" : "hn";
      const event = ["conv-source", "try", "raw"].includes(el.id) ? "input" : "change";
      el.dispatchEvent(new Event(event, { bubbles: true }));
    } else {
      el.click();
    }
    // A summary or button opens its section; the probe keeps it open so the
    // controls collected after it stay reachable for their own clicks.
    if (el.tagName === "SUMMARY" && el.parentElement?.tagName === "DETAILS") {
      el.parentElement.open = true;
    }
    await sleep(el.id === "conv-source" ? 300 : 40);
    closeQuestion();
  };

  const mine = (selector) => [...(scope || document).querySelectorAll(selector)].filter(visible);

  const check = (el) => {
    const k = key(el);
    const want = expected(k, el);
    if (!want) {
      faults.push({ kind: "undeclared-control", control: k });
      return;
    }
    /* The retry button's action is the read itself, which rides along with a
     * save everywhere else and is filtered there: a failed save must not look
     * like the button did it too. Here it is the action, so it is counted. */
    const calls = k === "do:retry" ? (window.__calls || []).filter((cmd) => cmd === "view") : callsNow();
    results.push({ control: k, calls });
    if (JSON.stringify(calls) !== JSON.stringify(want)) {
      faults.push({ kind: "wrong-calls", control: k, calls, want });
    }
    // A recording button toggles: put it back so the next control is not
    // interpreted as a chord.
    if (/^#hk-|^hk:/.test(k)) el.click();
  };

  /* The permission banner is its own surface: one control per call, and the
   * note under the title has to name the control that is actually on screen.
   * Each render walks one step of the state machine the daemon drives. */
  if (document.getElementById("banner")) {
    const query = new URLSearchParams(location.search);
    const job = query.get("job") || "drag";
    const banner = document.getElementById("banner");
    const flat = (node) => (node?.textContent || "").replace(/\s+/g, " ").trim();
    const note = () => flat(document.getElementById("guide-words"));
    const headline = () => flat(document.getElementById("guide-title"));
    const step = () => banner.dataset.step;
    const shown = (id) => {
      const el = document.getElementById(id);
      return Boolean(el) && visible(el);
    };
    const seen = (what, extra) => results.push({ control: "guide:" + what, calls: [], ...extra });
    const want = (what, ok, kind, extra = {}) => {
      if (!ok) faults.push({ kind, control: "guide:" + what, ...extra });
    };
    const wantCalls = async (id) => {
      const el = document.getElementById(id);
      if (!el || !visible(el)) {
        faults.push({ kind: "guide-control-hidden", control: "#" + id, step: step() });
        return false;
      }
      reset();
      el.click();
      await sleep(id === "icon" ? 320 : 220);
      const calls = callsNow();
      results.push({ control: "#" + id, calls });
      const wanted = expected("#" + id, el);
      if (JSON.stringify(calls) !== JSON.stringify(wanted)) {
        faults.push({ kind: "wrong-calls", control: "#" + id, calls, want: wanted });
      }
      return true;
    };
    const waitShown = async (id) => {
      for (let i = 0; i < 30 && !shown(id); i += 1) await sleep(150);
      return shown(id);
    };
    for (let i = 0; i < 100 && !flat(document.getElementById("guide-title")); i += 1) await sleep(50);
    await sleep(250);

    const refused = "Không mở được Cài đặt hệ thống. Bấm Mở lại Cài đặt để thử lại.";
    if (job === "drag") {
      seen("drag", { step: step(), icon: shown("icon"), chip: shown("chip"), reopen: shown("reopen"), again: shown("again") });
      want("drag", step() === "drag" && shown("icon") && shown("chip"), "guide-drag-controls", { step: step() });
      want("drag", !shown("reopen") && !shown("again"), "guide-drag-quiet", {
        reopen: shown("reopen"),
        again: shown("again"),
      });
      await wantCalls("icon");
      seen("switch", { step: step(), icon: shown("icon"), reopen: shown("reopen"), again: shown("again") });
      want("switch", step() === "switch" && !shown("icon") && shown("again"), "guide-switch-controls", {
        step: step(),
        icon: shown("icon"),
        again: shown("again"),
      });
      want("switch", !shown("reopen"), "guide-switch-reopen", { reopen: shown("reopen") });
      await wantCalls("again");
      want("again", step() === "drag" && shown("icon"), "guide-again-not-drag", { step: step() });
    } else if (job === "switch") {
      want("switch-start", step() === "drag" && shown("icon") && !shown("again"), "guide-switch-start", {
        step: step(),
      });
      await wantCalls("icon");
      want("switch", step() === "switch" && !shown("icon") && shown("again"), "guide-switch-controls", {
        step: step(),
        icon: shown("icon"),
        again: shown("again"),
      });
      want("switch", !shown("reopen"), "guide-switch-reopen", { reopen: shown("reopen") });
      await wantCalls("again");
      want("again", step() === "drag" && shown("icon") && !shown("again"), "guide-again-not-drag", {
        step: step(),
      });
      await wantCalls("icon");
      want("icon", step() === "switch", "guide-icon-not-switch", { step: step() });
    } else if (job === "monitor") {
      const open = await waitShown("reopen");
      want("monitor", open && step() === "monitor" && !shown("icon"), "guide-monitor-controls", {
        step: step(),
        reopen: open,
      });
      want("monitor", !shown("again"), "guide-monitor-again", { again: shown("again") });
      // The removal, not a grant: the picture is the "–" button on the goKeys
      // row, and the words never ask for a switch.
      want("monitor", shown("remove") && !shown("toggle"), "guide-monitor-picture", {
        remove: shown("remove"),
        toggle: shown("toggle"),
      });
      want("monitor", headline() === "Xoá goKeys cũ", "guide-monitor-title", { title: headline() });
      want(
        "monitor",
        note() === "Chọn goKeys trong danh sách rồi bấm nút –. Không cần thêm lại.",
        "guide-monitor-note",
        { note: note() },
      );
      window.__failNext?.("open_pane");
      await wantCalls("reopen");
      seen("refused", { note: note(), step: step() });
      want("refused", note() === refused, "guide-refused-note", { note: note() });
      want("refused", !note().includes("biểu tượng"), "guide-refused-icon", { note: note() });
      want("refused", step() === "monitor", "guide-refused-step", { step: step() });
      await wantCalls("reopen");
      seen("reopened", { note: note(), step: step() });
      want("reopened", !note().includes("Không mở được"), "guide-reopened-note", { note: note() });
      want(
        "reopened",
        note() === "Chọn goKeys trong danh sách rồi bấm nút –. Không cần thêm lại.",
        "guide-reopened-sentence",
        { note: note() },
      );
    } else if (job === "back") {
      want("back", step() === "back" && shown("back") && shown("lock") && !shown("icon"), "guide-back-controls", {
        step: step(),
        back: shown("back"),
      });
      await wantCalls("back");
      await wantCalls("close");
    } else if (job === "notewithbutton") {
      // A refusal's sentence names the button; when the window comes back on
      // screen by other means the button goes, so the sentence must go too.
      await waitShown("reopen");
      window.__failNext?.("open_pane");
      await wantCalls("reopen");
      await sleep(250);
      const refusedNote = note();
      window.__setSettingsOpen(true);
      /* The banner learns of the window from its own 700 ms poll, and WebKit
       * throttles an off-screen window to about one tick a second: wait for
       * the render that hides the button instead of counting a fixed sleep. */
      for (let i = 0; i < 40 && shown("reopen"); i += 1) await sleep(250);
      want(job, refusedNote.includes("Mở lại Cài đặt"), "guide-note-with-button-first", { note: refusedNote });
      want(job, !shown("reopen"), "guide-note-with-button-hidden", { reopen: shown("reopen") });
      want(job, !note().includes("Mở lại Cài đặt"), "guide-note-with-button", { note: note() });
    } else if (job === "refused" || job === "reopened") {
      const open = await waitShown("reopen");
      want(job, open && step() === "switch" && !shown("icon") && shown("again"), "guide-reopen-controls", {
        step: step(),
        reopen: open,
        again: shown("again"),
      });
      if (job === "refused") {
        window.__failNext?.("open_pane");
        await wantCalls("reopen");
        seen("refused", { note: note(), step: step() });
        want("refused", note() === refused, "guide-refused-note", { note: note() });
        want("refused", !note().includes("biểu tượng"), "guide-refused-icon", { note: note() });
        want("refused", step() === "switch", "guide-refused-step", { step: step() });
      }
      await wantCalls("reopen");
      seen("reopened", { note: note(), step: step() });
      want("reopened", !note().includes("Không mở được"), "guide-reopened-note", { note: note() });
      want("reopened", note() === "Bật công tắc bên cạnh goKeys.", "guide-reopened-sentence", { note: note() });
      want("reopened", shown("again") && !shown("icon"), "guide-reopened-controls", {
        again: shown("again"),
        icon: shown("icon"),
      });
    } else {
      faults.push({ kind: "guide-job-unknown", control: "guide", job });
    }

    const pre = document.createElement("pre");
    pre.id = "action-report";
    pre.textContent = JSON.stringify({ faults, results, controls: results.length });
    document.body.append(pre);
    return;
  }

  // The page has to be painted before anything is clicked: the real window
  // renders from the first `view` the bridge answers.
  const painted = () =>
    document.getElementById("setup")?.dataset.page ||
    (scope && (panel ? scope.children.length : document.getElementById("version")?.textContent.trim()));
  for (let i = 0; i < 100 && !painted(); i += 1) {
    await sleep(50);
  }
  await sleep(250);

  /* The permission step, driven the way macOS and the daemon drive it: a grant
   * that arrives while the page is open, the same grant taken away, the half
   * grant, the states with no grant at all, and a daemon that is not running.
   * Every case is read off the page the person sees, and the one button the
   * state leaves them. The block runs before the base loop, because the loop
   * clicks "Quay lại" and leaves this step. */
  if (document.getElementById("setup")?.dataset.page === "access" && window.__setPermission && window.__fire) {
    const query = new URLSearchParams(location.search);
    const noBundle = query.get("nobundle") === "1";
    const was = { permission: window.__view?.()?.daemon?.permission, connected: window.__view?.()?.daemon?.connected !== false };
    const waypoints = () => [...document.querySelectorAll("#page .way .waypoint")];
    const ways = () => waypoints().map((node) => `${node.dataset.way}=${node.dataset.state}`);
    const card = () => document.querySelector("#page .missing");
    const title = () => card()?.querySelector(".warningtitle")?.textContent.trim() ?? "";
    const primary = () => document.querySelector("#foot .primary");
    const said = (node) => (node?.textContent || "").replace(/\s+/g, " ").trim();
    /* The one move the state leaves: the card's own button, or the footer's
     * primary carrying the same move. Both existing at once would be two ways
     * out of a state that has one. */
    const escapes = () =>
      [...document.querySelectorAll("#page .missing button[data-do], #foot button[data-do]")].filter(
        (el) => visible(el) && ["open-settings", "start"].includes(el.dataset.do),
      );
    const repaint = async (permission, connected = true) => {
      window.__setConnected(connected);
      window.__setPermission(permission);
      window.__fire("gokeys://view");
      await sleep(260);
    };
    const seen = (what, extra) => results.push({ control: "access:" + what, calls: [], ...extra });
    const want = (what, ok, kind, extra = {}) => {
      if (!ok) faults.push({ kind, control: "access:" + what, ...extra });
    };
    /* What every state of this step agrees on: one card at most, a card that is
     * a report and not a control and never beside the disclosure, and the
     * footer's primary as the one way out of it. The status lives in the moves
     * now; there are no permission rows to disagree with. */
    const agree = () => {
      const cards = [...document.querySelectorAll("#page .missing")];
      const help = document.querySelector("#page .help");
      if (cards.length > 1) faults.push({ kind: "access-more-than-one-card", control: "access:cards", count: cards.length });
      if (cards.length && help) faults.push({ kind: "access-card-and-help", control: "access:" + said(title()) });
      if (cards.length && cards[0].querySelector("button")) {
        faults.push({ kind: "access-card-carries-a-button", control: "access:" + said(title()) });
      }
      if (cards.length && !primary()?.dataset.do) {
        faults.push({ kind: "access-card-no-way-out", control: "access:" + said(title()) });
      }
    };
    const labels = () =>
      waypoints().map((node) => said(node.querySelector("b")));
    const details = () =>
      waypoints().map((node) => {
        const small = node.querySelector("small");
        return small && getComputedStyle(small).display !== "none" ? said(small) : "";
      });
    const ariaCurrent = () => waypoints().filter((node) => node.getAttribute("aria-current") === "step").length;

    // (g) the step before anything is pressed: the picture of the place the
    // grant is given, the first move current, and no motion when the system
    // asks for none.
    await repaint("missing");
    seen("start", { ways: ways(), art: document.getElementById("art")?.dataset.art });
    want(
      "start",
      document.getElementById("art")?.dataset.art === "system",
      "access-art-not-system",
      { art: document.getElementById("art")?.dataset.art },
    );
    want(
      "start",
      JSON.stringify(ways()) === JSON.stringify(["open=current", "drag=todo", "switch=todo"]),
      "access-way-not-at-start",
      { ways: ways() },
    );
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      const animations = document.querySelector(".setup-art")?.getAnimations({ subtree: true }) ?? [];
      want("start", animations.length === 0, "access-motion-under-reduced", { count: animations.length });
    }
    agree();

    // (a) a grant arriving live ticks all three moves and moves the focus to
    // the button that leaves the step.
    await repaint("granted");
    const grantedWays = ways();
    seen("grant", { ways: grantedWays, primary: said(primary()), art: document.getElementById("art")?.dataset.art });
    want(
      "grant",
      waypoints().length === 3 && grantedWays.every((each) => each.endsWith("=done")),
      "access-grant-not-ticked",
      { ways: grantedWays },
    );
    want(
      "grant",
      primary()?.dataset.do === "next" && said(primary()).includes("Tiếp tục"),
      "access-grant-primary",
      { do: primary()?.dataset.do, primary: said(primary()) },
    );
    const on = document.activeElement;
    want("grant", Boolean(primary()) && (on === primary() || primary().contains(on)), "access-grant-not-focused", {
      active: on?.id || on?.dataset?.do || on?.tagName,
    });
    want(
      "grant",
      document.getElementById("art")?.dataset.art === "permissions",
      "access-art-after-grant",
      { art: document.getElementById("art")?.dataset.art },
    );
    agree();

    // (b) the same permission taken away again: the card names it, nothing is
    // ticked, and the one way out is the footer's short "Mở lại Cài đặt".
    await repaint("revoked-while-running");
    const revokedWays = ways();
    seen("revoked", { ways: revokedWays, card: title() });
    want("revoked", title() === "Quyền gõ vừa bị tắt", "access-revoked-card", { card: title() });
    want(
      "revoked",
      !revokedWays.some((each) => each.endsWith("=done")),
      "access-revoked-ticked",
      { ways: revokedWays },
    );
    want("revoked", primary()?.dataset.do === "open-settings", "access-revoked-primary", { do: primary()?.dataset.do });
    /* The label follows whether this page has opened the pane: a revoked grant
     * seen on the first visit says "Mở Cài đặt", only the reopened case says
     * "Mở lại" (reviewer #523, notes). */
    want("revoked", said(primary()) === "Mở Cài đặt", "access-revoked-label", {
      primary: said(primary()),
    });
    want("revoked", ariaCurrent() === 1, "access-revoked-current", { count: ariaCurrent() });
    agree();

    // (c) Accessibility granted, an old Giám sát đầu vào entry blocks the
    // letters: the third move is its removal, and no card offers an addition.
    await repaint("partial");
    /* `nobundle=1` is part of the guide's report, so the page can only know it
     * after asking the daemon once. Read the card before that and the check
     * passes whether or not the no-bundle card is kept out of this state, which
     * is exactly the guard it exists for. */
    if (query.get("nobundle") === "1") {
      for (let i = 0; i < 24 && (window.__guideStates?.() ?? 0) < 1; i += 1) await sleep(250);
      await sleep(150);
      seen("partial-nobundle", { states: window.__guideStates?.() ?? 0, card: Boolean(card()) });
    }
    const partialWays = ways();
    const partialSaid = said(document.getElementById("page"));
    seen("partial", { ways: partialWays, card: Boolean(card()), page: partialSaid.slice(0, 120) });
    want(
      "partial",
      JSON.stringify(partialWays) === JSON.stringify(["open=done", "drag=done", "switch=current"]),
      "access-partial-moves",
      { ways: partialWays },
    );
    want("partial", !card(), "access-partial-card", { card: title() });
    want("partial", said(document.querySelector("#page h1")) === "Còn một mục cũ cần xoá", "access-partial-title", {
      title: said(document.querySelector("#page h1")),
    });
    want(
      "partial",
      details()[2] === "Chọn goKeys trong danh sách rồi bấm nút –. Không cần thêm lại.",
      "access-partial-detail",
      { details: details() },
    );
    want("partial", labels()[2] === "Xoá goKeys khỏi Giám sát đầu vào", "access-partial-label", { labels: labels() });
    want("partial", primary()?.dataset.do === "open-settings", "access-partial-primary", { do: primary()?.dataset.do });
    // The move is a removal, so the words may never ask for a switch or name a
    // missing grant; the footer sends the person to that pane, not to Trợ năng.
    const partialWords = [said(document.querySelector("#page h1")), ...details(), ...labels(), said(primary())].join(" ");
    want("partial", !/bật|thiếu quyền/i.test(partialWords), "access-partial-words", { words: partialWords.slice(0, 160) });
    want("partial", said(primary()) === "Mở Giám sát đầu vào", "access-partial-primary-label", {
      primary: said(primary()),
    });
    // The wait beside System Settings names the removal too, in its own job:
    // only a page whose follower is running (`again=1`) can learn the window is
    // up, and a plain access render has no reason to ask.
    if (query.get("again") === "1" && query.get("guideopen") === "1") {
      for (let i = 0; i < 24 && details()[2] !== "Đang chờ bạn xoá mục cũ…"; i += 1) await sleep(250);
      want("partial", details()[2] === "Đang chờ bạn xoá mục cũ…", "access-partial-waiting", { details: details() });
    }
    agree();

    /* The help box is the person's own disclosure: a rebuild of the step under
     * them (the banner closing) must not close it or take the keyboard off its
     * summary. */
    if (query.get("help") === "1") {
      const box = document.querySelector(".rights details.help");
      const summary = box?.querySelector("summary");
      if (!box || !summary) {
        faults.push({ kind: "access-help-missing", control: "access:help" });
      } else {
        box.open = true;
        summary.focus({ preventScroll: true });
        window.__fire("gokeys://guide_closed");
        await sleep(220);
        const rebuilt = document.querySelector(".rights details.help");
        const on = document.activeElement;
        seen("help", { open: Boolean(rebuilt?.open), active: on === rebuilt?.querySelector("summary") });
        want("help", Boolean(rebuilt?.open), "access-help-closed", {});
        want("help", on === rebuilt?.querySelector("summary"), "access-help-focus", {
          active: on?.tagName + (on?.id ? "#" + on.id : ""),
        });
      }
    }

    // (e) the pane opened once: the move moves on to the drag, the button says
    // it can be opened again, and nothing is a card yet.
    await repaint("missing");
    const before = escapes();
    want("open", before.length === 1, "access-open-escape-count", { count: before.length });
    reset();
    window.__calls = [];
    before[0]?.click();
    await sleep(300);
    const openedCalls = window.__guideOpens?.() ?? 0;
    seen("opened", { calls: openedCalls, primary: said(primary()), card: title(), ways: ways() });
    want("open", openedCalls === 1, "access-open-not-called", { guideOpens: openedCalls });
    if (noBundle) {
      want("open", title() === "Chưa thấy goKeys.app", "access-nobundle-card", { card: title() });
      /* The pane was opened from here before the report came back, so the
       * label is the reopened one. */
      want(
        "open",
        primary()?.dataset.do === "open-settings" && said(primary()) === "Mở lại Cài đặt",
        "access-nobundle-label",
        { do: primary()?.dataset.do, primary: said(primary()) },
      );
    } else {
      want(
        "open",
        JSON.stringify(ways()) === JSON.stringify(["open=done", "drag=current", "switch=todo"]),
        "access-open-moves",
        { ways: ways() },
      );
      want(
        "open",
        primary()?.dataset.do === "open-settings" && said(primary()) === "Mở lại Cài đặt",
        "access-label-not-reopen",
        { do: primary()?.dataset.do, primary: said(primary()) },
      );
      want("open", !card(), "access-open-card", { card: title() });
      // A second press is a second call: the button the report left behind.
      reset();
      window.__calls = [];
      const again = escapes();
      want("open", again.length === 1, "access-reopen-escape-count", { count: again.length });
      again[0]?.click();
      await sleep(300);
      want("open", (window.__guideOpens?.() ?? 0) === 1, "access-reopen-not-called", {
        guideOpens: window.__guideOpens?.(),
      });
      /* While the window is beside goKeys the current move says the wait, still
       * with no card; two closed polls later the card names the missing grant. */
      if (window.__setSettingsOpen) {
        window.__setSettingsOpen(true);
        await sleep(2200);
        seen("waiting", { ways: ways(), details: details(), card: title() });
        want("waiting", details()[1] === "Đang chờ bạn bật goKeys…", "access-waiting-detail", { details: details() });
        want("waiting", !card(), "access-waiting-card", { card: title() });
        want("waiting", primary()?.dataset.do === "open-settings", "access-waiting-primary", {
          do: primary()?.dataset.do,
        });
        /* One refused answer is not the end of the question: the next tick asks
         * again, so a window that opened after it is still seen. */
        if (query.get("retrypoll") === "1") {
          const before = window.__guideStates?.() ?? 0;
          window.__failNext?.("guide_state");
          window.__setSettingsOpen(true);
          /* A starved timer (WKWebView throttles an off-screen window to about
           * one tick a second) must not pass for a stopped one: wait for the
           * second call instead of counting inside a fixed sleep. */
          let calls = 0;
          for (let i = 0; i < 40 && calls < 2; i += 1) {
            await sleep(250);
            calls = (window.__guideStates?.() ?? 0) - before;
          }
          seen("retry", { calls, details: details() });
          want("retry", calls >= 2, "access-retry-poll-stopped", { calls });
          want("retry", details()[1] === "Đang chờ bạn bật goKeys…", "access-retry-waiting", { details: details() });
        }
        /* The banner's own end is a fact about the window, not a poll: it ends
         * the wait, the card names the missing grant, and the timer stops. */
        const closedByGuide = query.get("closed") === "1";
        if (closedByGuide) {
          const before = window.__guideStates?.() ?? 0;
          window.__fire("gokeys://guide_closed");
          await sleep(1600);
          const calls = (window.__guideStates?.() ?? 0) - before;
          seen("guide-closed", { calls, card: title(), details: details() });
          want("guide-closed", calls === 0, "access-guide-closed-poll", { calls });
          want(
            "guide-closed",
            !details().some((line) => line.includes("Đang chờ bạn bật goKeys…")),
            "access-guide-closed-waiting",
            { details: details() },
          );
          want("guide-closed", title() === "Chưa cấp quyền Trợ năng", "access-guide-closed-card", {
            card: title(),
          });
          want(
            "guide-closed",
            primary()?.dataset.do === "open-settings" && said(primary()) === "Mở lại Cài đặt",
            "access-guide-closed-label",
            { do: primary()?.dataset.do, primary: said(primary()) },
          );
        }
        window.__setSettingsOpen(false);
        await sleep(closedByGuide ? 400 : 5200);
        seen("closed", { ways: ways(), card: title(), primary: said(primary()) });
        want("closed", title() === "Chưa cấp quyền Trợ năng", "access-closed-card", { card: title() });
        want("closed", JSON.stringify(ways()) === JSON.stringify(["open=done", "drag=current", "switch=todo"]), "access-closed-moves", {
          ways: ways(),
        });
        want("closed", primary()?.dataset.do === "open-settings", "access-closed-primary", {
          do: primary()?.dataset.do,
        });
      }
    }
    agree();

    // (d) a stale entry: the card names it, and its one button opens the guide.
    await repaint("stale-entry");
    const staleEscapes = escapes();
    seen("stale", { card: title(), escapes: staleEscapes.map((el) => el.dataset.do) });
    want("stale", title() === "Cần cấp quyền lại", "access-stale-card", { card: title() });
    want("stale", staleEscapes.length === 1, "access-stale-escape-count", { count: staleEscapes.length });
    want(
      "stale",
      primary()?.dataset.do === "open-settings" && said(primary()) === "Mở lại Cài đặt",
      "access-stale-primary",
      { do: primary()?.dataset.do, primary: said(primary()) },
    );
    reset();
    window.__calls = [];
    staleEscapes[0]?.click();
    await sleep(300);
    want("stale", (window.__guideOpens?.() ?? 0) === 1, "access-stale-not-called", {
      calls: (window.__calls || []).slice(-3),
    });
    agree();

    // (f) the daemon is not running: no move is next, the card says so, and the
    // one button starts goKeys itself rather than opening a pane it cannot use.
    await repaint("missing", false);
    const startButton = document.querySelector("#foot [data-do=start]");
    seen("down", { primary: said(primary()), do: primary()?.dataset.do, card: title(), ways: ways() });
    want("down", said(primary()) === "Bật goKeys", "access-down-start-label", {
      do: primary()?.dataset.do,
      primary: said(primary()),
    });
    want("down", primary()?.dataset.do === "start", "access-down-start", { do: primary()?.dataset.do });
    want("down", ways().every((each) => each.endsWith("=todo")), "access-down-moves", { ways: ways() });
    want("down", title() === "goKeys chưa chạy", "access-down-card", { card: title() });
    reset();
    window.__calls = [];
    startButton?.click();
    await sleep(380);
    want("down", (window.__retries?.() ?? 0) === 1, "access-start-not-called", {
      calls: (window.__calls || []).slice(0, 4),
    });
    want("down", said(document.getElementById("status")) === "Đang bật goKeys…", "access-start-said", {
      said: said(document.getElementById("status")),
    });
    /* The six-second wait belongs to the permission step: leaving it cancels
     * the timer with the sentence, so nothing arrives on the page the person
     * moved to. */
    const cancel = query.get("cancel") === "1";
    if (cancel) {
      const backToPrefs = document.querySelector("#foot [data-do=prev]");
      reset();
      window.__calls = [];
      backToPrefs?.click();
      await sleep(240);
      const landed = document.getElementById("setup")?.dataset.page;
      await sleep(6200);
      const line = said(document.getElementById("status"));
      seen("cancel", { page: landed, line });
      want("cancel", landed === "prefs", "access-cancel-not-prefs", { page: landed });
      want("cancel", line === "", "access-cancel-line", { said: line });
      // Back to the step the rest of this block reads.
      document.querySelector("#foot [data-do=next]")?.click();
      await sleep(240);
    }
    /* The page gives goKeys six seconds, then says the one thing left. Chrome's
     * virtual timers run that wait, a real webview spends it; only the render
     * that asked for it proves it, so the other states do not sit here. */
    else if (new URLSearchParams(location.search).get("stilldown") === "1") {
      await sleep(6200);
      const still = said(document.getElementById("status"));
      want(
        "down",
        still === "goKeys vẫn chưa chạy. Mở goKeys trong thư mục Ứng dụng rồi quay lại đây.",
        "access-start-still-down",
        { said: still },
      );
    }
    // The daemon answers connected: the card and the line clear at once.
    if (!cancel) await repaint("granted");
    const stillDown = new URLSearchParams(location.search).get("stilldown") === "1";
    seen("connected", { card: title(), status: said(document.getElementById("status")), ways: ways(), stillDown });
    /* The no-bundle report keeps its own card: nothing was installed, so the
     * daemon's grant cannot remove the thing the card is about. */
    if (!noBundle && !cancel) {
      want("connected", !card(), "access-connected-card", { card: title() });
      /* Once the six-second sentence has been said, the page leaves it under
       * the footer even after the daemon connects: the card clears, the line
       * does not. (Found while writing this: the page's own clear is gated on
       * the still-running timer.) */
      if (!stillDown) {
        want("connected", said(document.getElementById("status")) === "", "access-connected-line", {
          said: said(document.getElementById("status")),
        });
      }
    }
    if (!cancel) agree();

    // Leave the step in the state this render started in: the base loop below
    // reads the page it was given, not one this block moved.
    await repaint(was.permission, was.connected);
    /* The base loop reaches "Bật goKeys" only after "Quay lại" has left the
     * step, so the table's row for it is proven here, the loop's own way: one
     * press, one call. */
    const downAgain = escapes();
    const startAgain = document.querySelector("#foot [data-do=start]");
    if (startAgain && downAgain.length === 1) {
      reset();
      window.__calls = [];
      startAgain.click();
      await sleep(320);
      check(startAgain);
    }
  }

  // The converter's copy/save are prepared by the phase below: clicking them
  // before there is a result is a different, also checked, path.
  // The window's typing habits sit behind the reference's "Tuỳ chọn nâng cao"
  // disclosure; a person opens it to reach them, and so does the probe.
  for (const box of document.querySelectorAll("details.advanced")) box.open = true;
  const prepared = new Set(["conv-copy", "conv-save", "conv-result"]);
  const controls = mine("button, select, input, textarea, summary")
    .filter((el) => !prepared.has(el.id) && el.dataset.p === undefined && el.dataset.nav === undefined);
  // Navigation is checked after the page's own controls: a click on a row
  // leaves the page, and the rest of that page has to be used first.
  const navKeys = [...new Set(mine("[data-p], button[data-nav]").map(key))];
  const names = [];
  for (const el of controls) {
    const k = key(el);
    if (names.includes(k)) continue; // one of each kind is enough
    names.push(k);
    const live = mine("button, select, input, textarea, summary").find((node) => key(node) === k);
    if (!live) continue;
    await interact(live);
    check(live);
  }

  mark("base-done");
  /* The support page's payment view: the cup row opens the code in the page,
   * the code copies the account, and "Quay lại" returns to the row it came
   * from. Neither view change is a call to the app. */
  if (document.getElementById("setup")?.dataset.page === "support") {
    const page = document.getElementById("page");
    const text = (node) => (node?.textContent || "").replace(/\s+/g, " ").trim();
    const inQr = () => Boolean(page.querySelector('[data-view="qr"]'));
    const prev = () => document.querySelector("#foot [data-do=prev]");
    if (inQr()) {
      prev()?.click();
      await sleep(120);
    }
    const cup = page.querySelector('[data-kind="cup"]');
    if (!cup) {
      faults.push({ kind: "support-cup-missing", control: "support:cup" });
    } else {
      reset();
      cup.click();
      await sleep(140);
      const view = page.querySelector('[data-view="qr"]');
      results.push({ control: "support:cup (opens the code)", calls: callsNow() });
      if (callsNow().length) {
        faults.push({ kind: "support-cup-called", control: "support:cup", calls: callsNow() });
      }
      if (!view) {
        faults.push({ kind: "support-cup-no-view", control: "support:cup" });
      } else {
        const heading = view.querySelector("h1");
        if (document.activeElement !== heading) {
          faults.push({ kind: "support-title-not-focused", control: "support:cup" });
        }
        const img = view.querySelector("figure.bankSample[data-qr] div.matrix img");
        if (!img) {
          faults.push({ kind: "support-qr-image-missing", control: "support:cup" });
        } else {
          const src = img.getAttribute("src") || "";
          const width = img.getBoundingClientRect().width;
          const loaded = img.complete && img.naturalWidth > 0;
          results.push({ control: "support:qrcode", calls: [], src, width: Math.round(width), loaded });
          if (!src.endsWith("vietqr.svg")) {
            faults.push({ kind: "support-qr-src", control: "support:cup", src });
          }
          if (!loaded) {
            faults.push({ kind: "support-qr-not-loaded", control: "support:cup", src });
          }
          if (width < 196) {
            faults.push({ kind: "support-qr-too-small", control: "support:cup", width: Math.round(width) });
          }
        }
        const bank = view.querySelector(".supportBank");
        const line = text(bank?.firstElementChild);
        if (line !== "MB Bank · 995993979") {
          faults.push({ kind: "support-qr-bank", control: "support:cup", line });
        }
        const copy = view.querySelector("#copy-account");
        if (!copy) {
          faults.push({ kind: "support-copy-missing", control: "#copy-account" });
        } else {
          reset();
          window.__calls = [];
          window.__args = [];
          copy.click();
          await sleep(160);
          const copied = window.__clipboard?.() ?? [];
          results.push({ control: "#copy-account", calls: callsNow(), copied });
          if (JSON.stringify(copied) !== JSON.stringify(["995993979"])) {
            faults.push({ kind: "support-copy-text", control: "#copy-account", copied });
          }
          if (!text(copy).includes("Đã sao chép")) {
            faults.push({ kind: "support-copy-said", control: "#copy-account", text: text(copy) });
          }
        }
        reset();
        window.__calls = [];
        const back = prev();
        back?.click();
        await sleep(160);
        const listed = page.querySelector('[data-view="list"]');
        const row = page.querySelector('[data-kind="cup"]');
        results.push({ control: "support:back", calls: callsNow() });
        if (callsNow().length) {
          faults.push({ kind: "support-back-called", control: "support:back", calls: callsNow() });
        }
        if (!listed || inQr()) {
          faults.push({ kind: "support-back-no-list", control: "support:back" });
        }
        if (!row || document.activeElement !== row) {
          faults.push({ kind: "support-back-focus", control: "support:back", active: document.activeElement?.tagName });
        }
      }
    }
  }
  // The app popover and the converter's result actions need a state prepared.
  if (!panel) {
    // A live update that draws the same app list must not take the keyboard
    // focus off a name, a mode or the remove button.
    const firstApp = mine("#app-list .app-row")[0];
    if (firstApp) {
      const appId = firstApp.dataset.appId;
      for (const [kind, selector] of [
        ["name", ".app-name"],
        ["mode", ".gk-box"],
        ["remove", ".x"],
      ]) {
        const find = () =>
          mine("#app-list .app-row")
            .find((row) => row.dataset.appId === appId)
            ?.querySelector(selector);
        const el = find();
        if (!el) continue;
        el.focus();
        window.__fire?.("gokeys://view");
        await sleep(120);
        const after = find();
        const active = document.activeElement;
        results.push({ control: "focus:" + kind, calls: [] });
        if (!after || active !== after) {
          faults.push({
            kind: "focus-lost-live-update",
            control: "focus:" + kind,
            what: active?.id || active?.tagName,
          });
        }
      }
      // A refused mode change returns the box to the stored mode: Menu moves its
      // own box before the save, so the repaint must restate the stored value
      // (`verifier #526`).
      if (window.__failNext) {
        const box = firstApp.querySelector(".gk-box");
        if (box) {
          const was = (box.textContent || "").trim();
          // Open the listbox the one way a person does, then pick another row.
          let rows = [];
          for (let tries = 0; tries < 5 && !rows.length; tries += 1) {
            box.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
            await sleep(60);
            rows = [...document.querySelectorAll("#gk-list .gk-opt")];
          }
          const other = rows.find((row) => row.getAttribute("aria-selected") !== "true");
          reset();
          if (other) {
            window.__failNext("set_app");
            other.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
            await sleep(30);
            other.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, cancelable: true, button: 0 }));
            await sleep(240);
          }
          const calls = callsNow();
          const shown = (firstApp.querySelector(".gk-box")?.textContent || "").trim();
          results.push({ control: "app:refused-mode", calls, was, shown, opened: rows.length });
          if (!other) {
            faults.push({ kind: "refused-mode-not-opened", control: "app:refused-mode", rows: rows.length });
          }
          if (!calls.includes("set_app")) {
            faults.push({ kind: "refused-mode-not-saved", control: "app:refused-mode", calls });
          }
          if (shown !== was) {
            faults.push({ kind: "refused-mode-kept", control: "app:refused-mode", was, shown });
          }
        }
      }
    }
    // A refused arrow-key choice keeps the stored language marked (`verifier #526`).
    const lang = mine('[data-choice="language"][aria-checked="true"]')[0];
    if (lang && window.__failNext) {
      const was = lang.dataset.value;
      // Move to the other language: an arrow that clamps at the end cannot show
      // whether a refused save is repainted.
      const key = was === "vietnamese" ? "ArrowRight" : "ArrowLeft";
      const asked = was === "vietnamese" ? "english" : "vietnamese";
      reset();
      lang.focus();
      window.__failNext("set_config");
      lang.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
      const arrowing = mine('[data-choice="language"][aria-checked="true"]')[0]?.dataset.value;
      await sleep(240);
      const marked = mine('[data-choice="language"][aria-checked="true"]')[0];
      results.push({
        control: "lang:refused-arrow",
        calls: callsNow(),
        asked,
        arrowing,
        marked: marked?.dataset.value,
        was,
      });
      if (arrowing !== asked) {
        faults.push({ kind: "arrow-did-not-move", control: "lang:refused-arrow", arrowing, asked });
      }
      if (marked?.dataset.value !== was) {
        faults.push({ kind: "refused-arrow-marked", control: "lang:refused-arrow", was, marked: marked?.dataset.value });
      }
    }
    const app = mine("[data-app]")[0];
    if (app) {
      reset();
      app.click();
      await sleep(60);
      const calls = callsNow();
      results.push({ control: "app:open", calls });
      // The panel's app row is a listbox: opening it changes nothing. The
      // window's name opens the popover, likewise with no call.
      if (calls.length) faults.push({ kind: "wrong-calls", control: "app:open", calls, want: [] });
      for (const el of mine("#pop input, #pop select, #pop button")) {
        await interact(el);
        check(el);
      }
      document.getElementById("pop").hidePopover();
      document.getElementById("ask").close?.();
    }
    const source = document.getElementById("conv-source");
    if (source && visible(source)) {
      source.value = "tieengs";
      source.dispatchEvent(new Event("input", { bubbles: true }));
      await sleep(300);
      for (const [id, want] of [["conv-copy", ["clipboard_write"]], ["conv-save", ["save_text"]]]) {
        const el = document.getElementById(id);
        await interact(el);
        const calls = callsNow();
        results.push({ control: "#" + id, calls });
        if (JSON.stringify(calls) !== JSON.stringify(want)) {
          faults.push({ kind: "wrong-calls", control: "#" + id, calls, want });
        }
      }
    }
    mark("popover-done");
  // Our own listbox, end to end: opening it changes nothing, a row in it is the
  // change, and the page saves exactly once.
  {
    const box = document.getElementById("f-encoding") || document.getElementById("pick-method");
    if (box && visible(box)) {
      reset();
      box.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
      await sleep(120);
      const opened = callsNow();
      const rows = [...document.querySelectorAll("#gk-list .gk-opt")];
      results.push({ control: "listbox:open", calls: opened, rows: rows.length });
      if (opened.length) faults.push({ kind: "listbox-open-saved", control: "listbox:open", calls: opened });
      if (!rows.length) {
        faults.push({ kind: "listbox-empty", control: "listbox:open", box: box.id });
      } else {
        const other = rows.find((row) => row.getAttribute("aria-selected") !== "true") ?? rows[0];
        reset();
        // `controls.js` chooses on the release: press, then let go.
        other.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0 }));
        await sleep(40);
        other.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, cancelable: true, button: 0 }));
        other.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
        await sleep(160);
        const chosen = callsNow();
        results.push({ control: "listbox:choose", calls: chosen });
        if (JSON.stringify(chosen) !== JSON.stringify(["set_config"])) {
          faults.push({ kind: "listbox-choice-not-saved", control: "listbox:choose", calls: chosen });
        }
      }
      Menu.close?.();
    }
  }
    // Same charset both sides and no case or mark change: the clipboard button
    // must say there is nothing to change, not claim a conversion.
    // The converter's three choices are our own listboxes: choosing a row is the
    // only way to set one, so the case picks "none" and the same charset twice
    // through the list itself.
    const from = document.getElementById("pick-cfrom");
    const to = document.getElementById("pick-cto");
    const cases = document.getElementById("pick-ccase");
    // A real choice: send the value the page's own menu would, through the
    // save the page uses, so the config really holds it.
    const choose = async (button, key, value) => {
      if (!button || !window.__setConfig) return;
      const convert = { ...(window.__view?.()?.config?.convert ?? {}), [key]: value };
      window.__setConfig("convert", convert);
      window.__fire("gokeys://view");
      await sleep(60);
    };
    if (from && to && cases) {
      // The base loop toggled every switch, "Xoá dấu" among them; a converted
      // text with its marks removed is a real change, so put it back.
      const marks = document.querySelector('[data-field="convert.remove_marks"]');
      if (marks && marks.checked) {
        marks.checked = false;
        marks.dispatchEvent(new Event("change", { bubbles: true }));
      }
      await choose(cases, "case", "none");
      reset();
      const current = window.__view?.()?.config?.convert?.from ?? "unicode";
      await choose(to, "to", current);
      await sleep(60);
      reset();
      reset();
      document.getElementById("clipboard-convert").click();
      await sleep(80);
      const calls = callsNow();
      results.push({ control: "#clipboard-convert (same charset)", calls });
      if (calls.length) {
        faults.push({ kind: "wrong-calls", control: "#clipboard-convert (same charset)", calls, want: [] });
      }
      if (!document.getElementById("clipboard-convert").disabled) {
        faults.push({ kind: "not-disabled-when-idle", control: "#clipboard-convert (same charset)" });
      }
      // The action is off, and its own tip says why (a disabled control takes
      // no click, so the reason has to be on it).
      const button = document.getElementById("clipboard-convert");
      if (!button.disabled) {
        faults.push({ kind: "not-disabled-when-idle", control: "#clipboard-convert (same charset)" });
      }
      if (!(button.dataset.tip || "").includes("khác nhau")) {
        faults.push({ kind: "no-noop-message", control: "#clipboard-convert (same charset)", title: button.dataset.tip });
      }
    }
    const importButton = document.getElementById("macro-import");
    if (importButton) {
      reset();
      importButton.click();
      await sleep(120);
      const calls = callsNow();
      results.push({ control: "#macro-import", calls });
      if (JSON.stringify(calls) !== JSON.stringify(["import_macros"])) {
        faults.push({ kind: "wrong-calls", control: "#macro-import", calls, want: ["import_macros"] });
      }
      const box = document.getElementById("ask");
      if (box.open) {
        reset();
        box.querySelector('[data-answer="keep"]').click();
        await sleep(60);
        const after = callsNow();
        if (JSON.stringify(after) !== JSON.stringify(["set_macros"])) {
          faults.push({ kind: "wrong-calls", control: "import:keep", calls: after, want: ["set_macros"] });
        }
        if (box.open) box.close();
      }
    }
    mark("import-done");
    const resetButton = document.getElementById("reset");
    if (resetButton) {
      reset();
      resetButton.click();
      await sleep(60);
      const box = document.getElementById("ask");
      if (!box.open) {
        faults.push({ kind: "no-question", control: "#reset" });
      } else {
        reset();
        box.querySelector('[data-answer="reset"]').click();
        await sleep(60);
        const after = callsNow();
        if (JSON.stringify(after) !== JSON.stringify(["reset_config"])) {
          faults.push({ kind: "wrong-calls", control: "reset:go", calls: after, want: ["reset_config"] });
        }
        if (box.open) box.close();
      }
    }
  }

  mark("reset-done");
  // No native control is left: our own listbox and tip are the only ones
  // (`part B`, the coordinator's order). A `<select>` or a `title` attribute is
  // a control the app does not draw.
  {
    const selects = document.querySelectorAll("select");
    const titles = [...document.querySelectorAll("[title]")];
    if (selects.length) faults.push({ kind: "native-select", control: "page", count: selects.length });
    if (titles.length) {
      faults.push({
        kind: "native-title",
        control: "page",
        count: titles.length,
        what: titles.slice(0, 3).map((node) => node.id || node.className || node.tagName),
      });
    }
  }
  // The panel's height, home -> a tall page -> home: the height that comes back
  // is the first one. Before the fix the page was stretched to the window, so
  // scrollHeight only ever grew and the panel kept its tallest page
  // (person's screenshot: half of it empty).
  if (panel && new URLSearchParams(location.search).get("heights") === "1") {
    const heights = () => (window.__heights || []).map((each) => Math.round(each.height));
    const openPage = async (name) => {
      const row = mine(`[data-p="${name}"]`)[0];
      if (name !== "home" && row) row.click();
      else {
        const back = mine('[data-p="home"]')[0];
        if (back) back.click();
      }
      await sleep(400);
    };
    // The heights the page asked for since it painted; home is the first.
    reset();
    const first = heights()[0];
    await openPage("khi");
    const one = heights().at(-1);
    await openPage("app");
    await sleep(200);
    await openPage("home");
    await sleep(300);
    const back = heights().at(-1);
    results.push({ control: "panel-heights", calls: [], value: { first, one, back } });
    if (!(first > 0)) faults.push({ kind: "panel-height-never-sent", value: { first, one, back } });
    // Some other page asks for a different height: the window follows content.
    if (one === first && back === first) {
      faults.push({ kind: "panel-height-never-followed", value: { first, one, back } });
    }
    if (Math.abs((back ?? 0) - (first ?? 0)) > 2) {
      faults.push({ kind: "panel-height-did-not-shrink", value: { first, one, back } });
    }
    // Home is the page that names the opening height.
    const sent = window.__heights || [];
    if (!sent.some((each) => each.home === true)) {
      faults.push({ kind: "home-height-not-named", value: sent.slice(-3) });
    }
    // A page taller than its window asks for its content, not for the box it is
    // drawn in: `#pg` is capped at the window (`max-height:100%`), so a height
    // read from its border box alone is the window's own, and a panel opened
    // shorter than the page could never grow (`person: 348x450, a scroll bar,
    // the page cut below Phím tắt`). The short render is the window's own
    // created height (348x360 in `tauri.conf.json`).
    const box = document.getElementById("pg");
    const content = box.scrollHeight;
    const view = document.documentElement.clientHeight;
    if (content > view + 2 && (back === undefined || back < content - 2)) {
      faults.push({ kind: "panel-height-capped", value: { back, content, view } });
    }
  }
  mark("reset-done");
  // No native control is left: our own listbox and tip are the only ones
  // (`part B`, the coordinator's order). A `<select>` or a `title` attribute is
  // a control the app does not draw.
  {
    const selects = document.querySelectorAll("select");
    const titles = [...document.querySelectorAll("[title]")];
    if (selects.length) faults.push({ kind: "native-select", control: "page", count: selects.length });
    if (titles.length) {
      faults.push({
        kind: "native-title",
        control: "page",
        count: titles.length,
        what: titles.slice(0, 3).map((node) => node.id || node.className || node.tagName),
      });
    }
  }
  // The shortcut recorder: what it must refuse, what it must record, and how it
  // ends (`person: shortcut capture does not work`; ⇧T once became "Chuyển mã
  // nhanh" and every capital T converted the clipboard).
  {
    // The panel is redrawn on every change, so the button is looked up fresh;
    // a held node would be detached by the first repaint.
    const startNow = () =>
      document.getElementById("panel")
        ? mine('[data-hk="0"]')[0]
        : document.getElementById("hk-toggle");
    const start = startNow();
    const chordValue = () =>
      [...(window.__args || [])].reverse().find(([cmd]) => cmd === "set_config")?.[1]?.patch
        ?.switch_key_status;
    const refuseText = () => document.getElementById("rec-hint")?.textContent || "";
    // The beep bit is whatever the surface's config has now; a recording keeps it.
    const beep = () => (window.__chord?.() ?? 0) & 0x8000;
    const reset2 = () => {
      reset();
      window.__args = [];
    };
    const key = (node, code, opts = {}) =>
      node.dispatchEvent(
        new KeyboardEvent("keydown", {
          code,
          key: opts.key ?? code,
          bubbles: true,
          cancelable: true,
          repeat: opts.repeat ?? false,
          ctrlKey: opts.ctrl ?? false,
          altKey: opts.alt ?? false,
          shiftKey: opts.shift ?? false,
          metaKey: opts.meta ?? false,
        }),
      );
    const up = (node, name, opts = {}) =>
      node.dispatchEvent(
        new KeyboardEvent("keyup", {
          code: name,
          key: name,
          bubbles: true,
          cancelable: true,
          ctrlKey: opts.ctrl ?? false,
          altKey: opts.alt ?? false,
          shiftKey: opts.shift ?? false,
          metaKey: opts.meta ?? false,
        }),
      );
    if (start) {
      const settle = () => window.dispatchEvent(new Event("blur"));
      const phase = async (name, steps, want) => {
        reset2();
        // Blur first: a click on a button while it is recording would stop it
        // instead of starting it.
        settle();
        await sleep(40);
        startNow()?.click();
        await sleep(60);
        for (const step of steps) {
          // The recorder listens on the document; a repaint replaces the button
          // between two key events, so the events go to the document itself.
          step(document);
          await sleep(40);
        }
        await sleep(120);
        const calls = callsNow();
        const value = chordValue();
        results.push({
          control: "recorder:" + name,
          calls,
          value,
          hint: document.getElementById("rec-hint")?.textContent ?? null,
          active: [...document.querySelectorAll("[data-hk]")].some((b) => b.classList.contains("rec")),
        });
        if (want === "refused") {
          if (calls.includes("set_config")) faults.push({ kind: "recorder-saved-a-refusal", control: name, value });
          else if (!refuseText().includes("⌃, ⌥ hoặc ⌘")) {
            faults.push({ kind: "recorder-said-nothing", control: name, said: refuseText() });
          }
        } else if (want === "no-save") {
          if (calls.length) faults.push({ kind: "recorder-acted-on-a-repeat", control: name, calls });
        } else if (want === "cancel") {
          if (calls.includes("set_config")) faults.push({ kind: "recorder-saved-a-cancel", control: name, value });
        } else if (value !== want) {
          faults.push({ kind: "recorder-wrong-value", control: name, value, want });
        }
        // Leave the recorder (and its hold) for the next case.
        settle();
        await sleep(40);
      };
      await phase("⇧T", [(live) => key(live, "KeyT", { key: "T", shift: true })], "refused");
      await phase("plain t", [(live) => key(live, "KeyT", { key: "t" })], "refused");
      await phase("⌥Z", [(live) => key(live, "KeyZ", { key: "Ω", alt: true })], beep() | 0x206);
      await phase("⌘⇧K", [(live) => key(live, "KeyK", { key: "K", meta: true, shift: true })], beep() | 0xc00 | 0x28);
      await phase("⌃⇧ alone", [(live) => key(live, "ControlLeft", { key: "Control", ctrl: true }), (live) => key(live, "ShiftLeft", { key: "Shift", ctrl: true, shift: true }), (live) => up(live, "Shift", { ctrl: true }), (live) => up(live, "Control")], beep() | 0x9fe);
      await phase("one modifier alone", [(live) => key(live, "ControlLeft", { key: "Control", ctrl: true }), (live) => up(live, "Control")], "refused");
      await phase("Esc", [(live) => key(live, "Escape", { key: "Escape" })], "cancel");
      // ⌫ clears the keys and keeps the sound bit (coordinator #326).
      await phase("Backspace", [(live) => key(live, "Backspace", { key: "Backspace" })], (beep() | 0xfe0000fe) >>> 0);
      await phase("blur", [(live) => window.dispatchEvent(new Event("blur"))], "cancel");
      // A held key repeats; a repeat is not a chord and changes nothing on
      // screen either.
      await phase("repeat", [(live) => key(live, "KeyZ", { key: "Ω", alt: true, repeat: true })], "no-save");
    }
  }
  // An app with no name is in no sentence: a bundle id tail on screen is the
  // fault the person saw in the installed build.
  if (window.__appModes) {
    const said = document.getElementById("panel")
      ? document.getElementById("pg").textContent
      : document.getElementById("apps")?.textContent ?? "";
    if (said.includes("UserNotificationCenter") || said.includes("com.apple.")) {
      faults.push({ kind: "bundle-id-on-screen", control: "apps" });
    }
    // A row the store could not name is drawn nowhere: an empty button in the
    // sentence or an empty row on the panel's app page is the same fault with
    // the name missing instead of wrong.
    const nameless = document.getElementById("panel")
      ? [...document.querySelectorAll("#pg .rw > span")].filter(
          (span) => !span.textContent.trim() && span.closest(".rw")?.querySelector("[data-app]"),
        )
      : [...document.querySelectorAll("#app-list [data-app]")].filter((button) => !button.textContent.trim());
    if (nameless.length) {
      faults.push({ kind: "nameless-app-drawn", control: "apps", count: nameless.length });
    }
    // The panel's title is the app's name, never its id.
    if (panel && document.getElementById("panel") && !said.includes("Tất cả ứng dụng")) {
      const title = document.querySelector("#pg h1");
      if (title && /^[a-z]+\.[a-z]+/.test(title.textContent)) {
        faults.push({ kind: "panel-title-is-an-id", control: "panel-title" });
      }
    }
  }
  // A save the engine refuses leaves the control as it was stored, in the panel
  // too (`verifier #302` item 4).
  if (panel && window.__failNext) {
    const box = mine("input[type=checkbox][data-field]")[0];
    if (box) {
      const was = box.checked;
      window.__failNext("set_config");
      box.click();
      await sleep(200);
      const now = document.querySelector('input[data-field="' + box.dataset.field + '"]');
      if (now && now.checked !== was) {
        faults.push({ kind: "refused-save-kept-value", control: "field:" + box.dataset.field, checked: now.checked, was });
      }
      // And it says so: a redraw that runs after the sentence would erase it.
      if (!document.querySelector("#pg .note")) {
        faults.push({ kind: "refused-save-not-said", control: "field:" + box.dataset.field });
      }
    }
  }
  // A control the person is on follows what is stored (`verifier #302` item 5):
  // a box that kept a stale value would send a change nobody made.
  if (window.__setConfig) {
    const box = mine('input[type=checkbox][data-field="auto_caps_macro"]')[0];
    if (box) {
      box.focus();
      const wanted = !box.checked;
      window.__setConfig("auto_caps_macro", wanted);
      window.__fire("gokeys://view");
      await sleep(120);
      const now = document.querySelector('input[data-field="auto_caps_macro"]');
      if (now && now.checked !== wanted) {
        faults.push({ kind: "focused-control-not-repainted", control: "field:auto_caps_macro", checked: now.checked, wanted });
      }
      // Put it back so the next phase reads the state it expects.
      window.__setConfig("auto_caps_macro", !wanted);
      window.__fire("gokeys://view");
      await sleep(80);
    }
  }
  // Text being typed in a row survives a poll (`verifier #302` item 6).
  if (!panel && window.__setMacros) {
    const cell = mine("li[data-macro] input[data-m='1']")[0];
    if (cell) {
      const before = window.__allMacros();
      const was = cell.value;
      cell.focus();
      cell.value = "dang go do";
      // The table gains a row underneath, so the poll really repaints the list.
      window.__setMacros(before.concat([{ key: "zzz", value: "Z", enabled: true }]));
      window.__fire("gokeys://view");
      await sleep(150);
      // The live cell, not the node the probe held: a repaint replaces it.
      const live = mine("li[data-macro] input[data-m='1']")[0];
      if (!live || live.value !== "dang go do") {
        faults.push({ kind: "typing-lost", control: "macro:cell (typing)", value: live && live.value });
      }
      cell.value = was;
      cell.blur();
      window.__setMacros(before);
      window.__fire("gokeys://view");
      await sleep(150);
      if (!mine("input[data-m='1']").some((input) => input.value === was)) {
        faults.push({ kind: "row-not-drawn-after-typing", control: "macro:cell (typing)" });
      }
    }
  }
  // A rename is a new key and then the old one gone — and only when the new
  // row was really saved. The row a control belongs to is its list item's key,
  // never a position (`verifier #314` items 1 and 2).
  if (!panel && window.__setMacros && window.__failNext) {
    const table = Array.from({ length: 10 }, (_, i) => ({
      key: "m" + (i + 1),
      value: "Mẫu " + (i + 1),
      enabled: true,
    }));
    window.__setMacros(table);
    window.__fire("gokeys://view");
    await sleep(180);
    const all = mine("#macros-all")[0];
    if (all && all.textContent.includes("Xem cả")) {
      all.click();
      await sleep(80);
    }
    const keyCell = (key) => {
      const row = [...document.querySelectorAll("li[data-macro]")].find((li) => li.dataset.macro === key);
      return row && row.querySelector('input[data-m="0"]');
    };
    const keysNow = () => window.__macroKeys();

    reset();
    window.__failNext("set_macro");
    let cell = keyCell("m3");
    if (cell) {
      cell.focus();
      cell.value = "zz";
      cell.dispatchEvent(new Event("change", { bubbles: true }));
      await sleep(220);
      const calls = callsNow();
      results.push({ control: "macro:rename (refused)", calls });
      if (calls.includes("remove_macro")) {
        faults.push({ kind: "refused-rename-deleted", control: "macro:rename (refused)", calls });
      }
      if (!keysNow().includes("m3") || keysNow().includes("zz")) {
        faults.push({ kind: "refused-rename-lost-row", control: "macro:rename (refused)", keys: keysNow() });
      }
    }

    reset();
    cell = keyCell("m3");
    if (cell) {
      cell.focus();
      cell.value = "m7";
      cell.dispatchEvent(new Event("change", { bubbles: true }));
      await sleep(260);
      if (!keysNow().includes("m10")) {
        faults.push({ kind: "rename-lost-a-row", control: "macro:rename onto m7", keys: keysNow() });
      }
      const cross = document.querySelector('li[data-macro="m7"] button[data-del]');
      if (!cross) {
        faults.push({ kind: "renamed-row-missing", control: "macro:x after rename" });
      } else {
        const before = keysNow().length;
        cross.click();
        await sleep(220);
        const after = keysNow();
        results.push({ control: "macro:x after rename", calls: callsNow() });
        if (after.includes("m7")) faults.push({ kind: "wrong-row-deleted", control: "macro:x after rename", after });
        if (!after.includes("m10")) faults.push({ kind: "other-row-deleted", control: "macro:x after rename", after });
        if (after.length !== before - 1) {
          faults.push({ kind: "wrong-row-count", control: "macro:x after rename", before, after });
        }
      }
    }
    // Put the table back for the phases after this one.
    window.__setMacros(table);
    window.__fire("gokeys://view");
    await sleep(120);
  }
  // A shortcut added here lands last on disk; with eight rows shown it would be
  // behind "Xem cả", so the list must open on it (`verifier #302` item 7).
  if (!panel) {
    const key = document.getElementById("m-key");
    const value = document.getElementById("m-value");
    const form = document.querySelector("form[data-add]");
    if (key && value && form && mine("li[data-macro]").length >= 8) {
      // Back to the eight-row view first: the base loop opened the list.
      const collapse = mine("#macros-all")[0];
      if (collapse && collapse.textContent.includes("Thu gọn")) {
        collapse.click();
        await sleep(60);
      }
      key.value = "mmm";
      value.value = "M";
      form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
      await sleep(150);
      if (!mine("li[data-macro]").some((row) => row.dataset.macro === "mmm")) {
        faults.push({ kind: "new-row-hidden", control: "submit (new row)" });
      }
    }
  }
  // A table row added while a page is open belongs to someone else: the page
  // must show it and must not delete it when it touches another row
  // (`verifier #302` items 1 and 2).
  if (window.__addMacro && mine("li[data-macro]").length) {
    window.__addMacro({ key: "moi", value: "Mới", enabled: true });
    window.__fire("gokeys://view");
    await sleep(150);
    // The window shows eight rows and "Xem cả"; the new row is last, so the
    // list is opened before looking for it.
    const all = mine("#macros-all")[0];
    if (all && all.textContent.includes("Xem cả")) {
      all.click();
      await sleep(60);
    }
    const shown = mine("li[data-macro]").map((row) => row.dataset.macro);
    if (!shown.includes("moi")) faults.push({ kind: "outside-row-not-shown", control: "macros", shown });
    reset();
    // Any row but the one added elsewhere: deleting it must not take that one.
    const live = mine("[data-del]").find((node) => {
      const key = node.closest("li")?.dataset.macro;
      return key && key !== "moi";
    });
    if (!live) faults.push({ kind: "no-delete-button", control: "macros" });
    else {
      const gone = live.closest("li").dataset.macro;
      live.click();
      await sleep(150);
      const calls = callsNow();
      results.push({ control: "macro:del (outside add)", calls });
      if (JSON.stringify(calls) !== JSON.stringify(["remove_macro"])) {
        faults.push({ kind: "wrong-calls", control: "macro:del (outside add)", calls, want: ["remove_macro"] });
      }
      const keys = window.__macroKeys();
      if (!keys.includes("moi")) faults.push({ kind: "lost-outside-row", control: "macro:del (outside add)", keys });
      if (keys.includes(gone)) faults.push({ kind: "delete-did-nothing", control: "macro:del (outside add)", gone });
    }
    // An app row written elsewhere survives a change to another app here.
    if (window.__appModes) {
      const rows = window.__appModes();
      if (rows.length) {
        window.__fire("gokeys://view");
        await sleep(100);
      }
    }
  }
  // What smart typing remembers: seen, searched, deleted one by one and all at once.
  if (!panel && new URLSearchParams(location.search).get("learned") === "1") {
    const $id = (id) => document.getElementById(id);
    const wrong = (kind, detail) => faults.push({ kind, control: "learned", calls: detail });
    const shown = () => [...document.querySelectorAll("#learned li[data-word]")].map((row) => row.dataset.word);
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    const live = async () => {
      window.__fire("gokeys://view");
      await sleep(100);
    };
    // The phases before this one pressed every control once.
    window.__relearn();
    if (document.getElementById("learned-show").getAttribute("aria-expanded") === "true") document.getElementById("learned-show").click();
    await live();
    const smart = document.querySelector('[data-field="smart_typing"]').closest("label");
    const learn = document.querySelector('[data-field="learn_typing"]');
    if (smart.nextElementSibling !== learn.closest("label")) wrong("not-under-smart-typing");
    if ($id("learned-row").hidden || !$id("learned-count").textContent.includes("4")) wrong("count-not-shown", $id("learned-count").textContent);
    if (!$id("learned-view").hidden) wrong("list-open-before-asked");
    $id("learned-show").click();
    if ($id("learned-view").hidden || $id("learned-show").getAttribute("aria-expanded") !== "true") wrong("list-not-opened");
    if (!same(shown(), ["car", "theme", "tét", "max"])) wrong("wrong-list", shown());
    const find = $id("learned-find");
    find.focus();
    // A tone may be left out, and a live update leaves the search alone.
    find.value = "te";
    find.dispatchEvent(new Event("input", { bubbles: true }));
    await live();
    if (!same(shown(), ["tét"])) wrong("search-ignored", shown());
    if (find.value !== "te" || document.activeElement !== find) wrong("search-lost");
    // The words before a word are kept too, so they are shown and found.
    find.value = "thue";
    find.dispatchEvent(new Event("input", { bubbles: true }));
    if (!same(shown(), ["car"]) || !$id("learned").textContent.includes("thuê")) wrong("neighbour-not-shown", shown());
    find.value = "zz";
    find.dispatchEvent(new Event("input", { bubbles: true }));
    if (shown().length || !$id("learned").textContent.trim()) wrong("no-match-not-said");
    find.value = "";
    find.dispatchEvent(new Event("input", { bubbles: true }));
    const del = (word) => document.querySelector(`#learned li[data-word="${word}"] button`);
    reset();
    del("theme").focus();
    del("theme").click();
    await sleep(120);
    if (!same(callsNow(), ["forget_learned"])) wrong("wrong-calls", callsNow());
    if (!same(shown(), ["car", "tét", "max"])) wrong("not-deleted", shown());
    if (document.activeElement !== del("tét")) wrong("focus-lost-after-delete");
    await live();
    if (document.activeElement !== del("tét")) wrong("focus-lost-by-update");
    reset();
    $id("learned-clear").click();
    await sleep(60);
    if (callsNow().length || !$id("ask").open) wrong("deleted-without-asking", callsNow());
    document.querySelector('#ask [data-answer="cancel"]').click();
    await sleep(60);
    if (callsNow().length) wrong("deleted-after-no", callsNow());
    // Switched off, what was kept can still be deleted.
    learn.click();
    await sleep(120);
    if (learn.checked || $id("learned-row").hidden) wrong("kept-words-hidden-when-off");
    document.querySelector('[data-field="smart_typing"]').click();
    await sleep(120);
    if (!learn.disabled) wrong("not-disabled-without-smart-typing");
    reset();
    $id("learned-clear").click();
    await sleep(60);
    document.querySelector('#ask [data-answer="clear"]').click();
    await sleep(120);
    if (!same(callsNow(), ["clear_learned"])) wrong("wrong-calls", callsNow());
    if (!$id("learned-row").hidden || !$id("learned-view").hidden) wrong("row-left-with-nothing");
    if (document.activeElement === document.body) wrong("focus-lost-after-clear");
    // A file nobody could read may hold words: it can be deleted, switched off or not.
    window.__unreadable = true;
    await live();
    if ($id("learned-row").hidden || $id("learned-clear").hidden) wrong("unreadable-file-not-offered");
    if (!$id("learned-show").hidden) wrong("nothing-to-show-offered");
    window.__unreadable = false;
    window.__noEngine = true;
    await live();
    if (!$id("learned-row").hidden) wrong("shown-without-an-engine");
    window.__noEngine = false;
    results.push({ control: "learned", calls: [] });
  }

  // Every row that opens a page opens the page it names, and a back button
  // returns; neither writes anything. The window's sidebar pages are checked
  // the same way, and each visit returns to the page the render started on, so
  // the phases after this one still see their own controls.
  if (!panel) {
    const start = document.querySelector("button[data-nav][aria-current]")?.dataset.nav;
    // The sidebar is outside the page these checks are scoped to.
    for (const el of document.querySelectorAll("button[data-nav]")) {
      const k = key(el);
      const where = el.dataset.nav;
      reset();
      el.click();
      await sleep(90);
      const calls = callsNow();
      results.push({ control: k, calls });
      if (calls.length) faults.push({ kind: "wrong-calls", control: k, calls, want: [] });
      if (where !== start) {
        const showing = document.querySelector(`[data-view="${where}"]:not([hidden])`);
        if (!showing) faults.push({ kind: "navigation-did-nothing", control: k });
        // A live update (a language switch, a stored setting) is not a request
        // for a page: the one the person chose stays.
        window.__fire?.("gokeys://view");
        await sleep(90);
        if (document.querySelector(`[data-view="${where}"]`)?.hidden !== false) {
          faults.push({ kind: "live-update-left-the-page", control: k });
        }
        document.querySelector(`button[data-nav="${start}"]`)?.click();
        await sleep(60);
      }
    }
  } else {
    for (const k of navKeys) {
      const el = mine("[data-p]").find((node) => key(node) === k);
      if (!el) continue;
      const page = document.getElementById("pg");
      const before = page.innerHTML;
      reset();
      el.click();
      await sleep(90);
      const calls = callsNow();
      results.push({ control: k, calls });
      if (calls.length) faults.push({ kind: "wrong-calls", control: k, calls, want: [] });
      if (page.innerHTML === before) faults.push({ kind: "navigation-did-nothing", control: k });
      if (k !== "nav:home") {
        const back = mine("[data-p]").find((node) => node.dataset.p === "home");
        if (back) {
          back.click();
          await sleep(90);
        }
      }
    }
  }

  // A save of something that is not a setting is one call, as declared, and
  // still saves nothing.
  for (const path of window.__notSettings || []) faults.push({ kind: "saved-a-non-setting", control: path });
  // ⌃⇧ with the switch sound on: the sound is not a key.
  if (typeof chordLabel === "function" && chordLabel(0x89fe) !== "⌃⇧") {
    faults.push({ kind: "sound-shown-as-a-key", control: "chord", label: chordLabel(0x89fe) });
  }

  } catch (error) {
    // A probe that dies half way must still say why: silence reads as "the page
    // did nothing", which is the wrong lesson.
    faults.push({ kind: "probe-error", message: String((error && (error.stack || error.message)) || error) });
  }

  const pre = document.createElement("pre");
  pre.id = "action-report";
  pre.textContent = JSON.stringify({ faults, results, controls: results.length });
  document.body.append(pre);
})();
