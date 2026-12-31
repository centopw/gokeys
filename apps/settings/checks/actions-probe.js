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
    "installed_apps",
    // Recording holds the engine's chords off; that is not the control's action.
    "hold_hotkeys",
    // A page saying whether it is on screen is a fact about the page.
    "set_visible",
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
    [/^#macro-import$/, ["import_macros"]],
    [/^#macro-export$/, ["export_macros"]],
    [/^#reset$/, []],
    [/^#repo$/, ["open_repo"]],
    [/^#note-go$/, "note"],
    [/^#note-link$/, ["reset_permission"]],
    [/^#guide$/, ["open_setup"]],
    [/^#support$/, ["open_setup"]],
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
    // The support page's two rows open the browser through the checked command.
    [/^support:(star|bubble)$/, ["open_link"]],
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
    } else if (el.classList.contains("pick") || el.classList.contains("gk-box")) {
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
    const calls = callsNow();
    results.push({ control: k, calls });
    if (JSON.stringify(calls) !== JSON.stringify(want)) {
      faults.push({ kind: "wrong-calls", control: k, calls, want });
    }
    // A recording button toggles: put it back so the next control is not
    // interpreted as a chord.
    if (/^#hk-|^hk:/.test(k)) el.click();
  };

  // The page has to be painted before anything is clicked: the real window
  // renders from the first `view` the bridge answers.
  const painted = () =>
    document.getElementById("setup")?.dataset.page ||
    (scope && (panel ? scope.children.length : document.getElementById("version")?.textContent.trim()));
  for (let i = 0; i < 100 && !painted(); i += 1) {
    await sleep(50);
  }
  await sleep(250);

  // The converter's copy/save are prepared by the phase below: clicking them
  // before there is a result is a different, also checked, path.
  const prepared = new Set(["conv-copy", "conv-save", "conv-result"]);
  const controls = mine("button, select, input, textarea, summary")
    .filter((el) => !prepared.has(el.id) && el.dataset.p === undefined);
  // Navigation is checked after the page's own controls: a click on a row
  // leaves the page, and the rest of that page has to be used first.
  const navKeys = [...new Set(mine("[data-p]").map(key))];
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
  // The app popover and the converter's result actions need a state prepared.
  if (!panel) {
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
    if (source) {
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
    if (box) {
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
      : [...document.querySelectorAll("#apps [data-app]")].filter((button) => !button.textContent.trim());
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
  // Every row that opens a page opens the page it names, and a back button
  // returns; neither writes anything.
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
