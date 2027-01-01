(() => {
  const q = new URLSearchParams(location.search);
  const state = q.get("state") || "";
  // The real process keeps a request number beside its page; the stub keeps one
  // per session so a guide round-trip followed by `?page=` is a newer request.
  let pageRequest = 1;
  try {
    pageRequest = Number(sessionStorage.getItem("gk-page-request") || "1") || 1;
    sessionStorage.setItem("gk-page-request", String(pageRequest));
  } catch {
    /* no storage: every load starts at the first request */
  }
  const requestedPage = q.get("page") || "";
  if (requestedPage) {
    pageRequest += 1;
    try {
      sessionStorage.setItem("gk-page-request", String(pageRequest));
    } catch {
      /* no storage: the page is still shown */
    }
  }
  window.__calls = [];
  // The daemon's permission, one word per state the page draws: the three
  // failed grants (a stale entry, one switched off again, one never given) and
  // the one that is half a grant. Any other `state` is read as before.
  const PERMISSION = {
    missing: "missing",
    partial: "partial",
    stale: "stale-entry",
    "stale-entry": "stale-entry",
    revoked: "revoked-while-running",
    "revoked-while-running": "revoked-while-running",
    unknown: "unknown",
  };
  const permission = PERMISSION[state] ?? "granted";
  // `nobundle=1`: the guide finds no goKeys.app to drag into the list.
  const noBundle = q.get("nobundle") === "1";
  // The guide's step is the daemon's answer; `step=` pins it for a check.
  const guideStep = q.get("step") || "";
  // Whether a System Settings window is beside goKeys. The page's own
  // `guide_state` poll is the only thing that can say so; a check switches it
  // while the page is open, the way a person closing the window does.
  let settingsOpen = q.get("guideopen") === "1" || q.get("guideopen") === "closed";
  let guideClosing = q.get("guideopen") === "closed";
  let guidePolls = 0;
  // `learned=1`: smart typing and its memory are on, and it remembers four words.
  let learned = [];
  window.__relearn = () => {
    learned = [["car", 5], ["theme", 3], ["tét", 2], ["max", 1]].map(([text, times]) => ({
      text,
      times,
      after: text === "car" ? ["mua", "thuê"] : [],
    }));
    Object.assign(view.config, { smart_typing: true, learn_typing: true });
  };
  // `faildrag=1`: the banner's drag is refused, so the page has to say so.
  const failDrag = q.get("faildrag") === "1";
  const view = {
    config: __CONFIG__,
    daemon: {
      connected: state !== "stopped" && state !== "down",
      health: "healthy",
      reason: "Đang gõ",
      paused_by: null,
      permission,
      tap_enabled: true,
      foreground_app: "com.apple.TextEdit",
      foreground_app_name: "TextEdit",
      retry: false,
      keys_seen: 12,
      macros_expanded: 1,
      language_switches: 1,
      dropped: 0,
      last_latency_us: 90,
      max_latency_us: 900,
      over_budget: 0,
      uptime_ms: 60000,
      last_event_ms: 1000,
      last_error: null,
      warning: null,
      // OpenKey is what the person has open; VieKeys is the app this one
      // replaced. Both get the sentence and a button.
      paused_by_engine:
        state === "old-engine" ? "VieKeys" : state === "openkey" ? "OpenKey" : null,
    },
    config_path: "~/config.json",
    notice: null,
    version: "0.1.0",
    page: requestedPage,
    page_request: Math.max(1, pageRequest),
  };
  if (q.get("learned") === "1") window.__relearn();
  // The tables are stateful: one-row writes answer the table as it now stands,
  // which is what the pages draw.
  let apps = [
    { id: "com.apple.TextEdit", name: "TextEdit", language: "vietnamese", encoding: "unicode", excluded: false },
    // No app of its own: the store answers with no name, and the pages must
    // leave it out rather than show a bundle id (`verifier`, 13:09 build).
    { id: "com.apple.UserNotificationCenter", name: "", language: "vietnamese", encoding: "", excluded: false },
  ];
  const installed = apps.concat([{ id: "com.apple.Safari", name: "Safari", language: "vietnamese", encoding: "", excluded: false }]);
  let macros = Array.from({ length: 10 }, (_, i) => ({ key: "m" + (i + 1), value: "Mẫu " + (i + 1), enabled: i !== 0 }));
  // `?apps=N` gives the panel N apps (0 and 8 are the height check's cases).
  const wantedApps = q.get("apps");
  if (wantedApps !== null) {
    const names = ["Mail", "Safari", "Notes", "Calendar", "Music", "Photos", "Maps", "Slack"];
    apps = names.slice(0, Number(wantedApps)).map((name, i) => ({
      id: "com.example.app" + i,
      name,
      language: i % 2 ? "english" : "vietnamese",
      encoding: "",
      excluded: false,
    }));
  }
  // The conflict line and "Xem cả N mục" only exist in their states; the bridge
  // answers with those states so both controls are really used.
  view.config.convert_hotkey = view.config.switch_key_status;
  window.__fire = (name) => window.__listeners?.[name]?.({ payload: view });
  /* The permission step's states, switched while the page is open: a grant that
   * arrives, one taken away, the daemon going down. `.fire` is the bridge's own
   * poll, so nothing here is a special path inside the page. */
  window.__setPermission = (value) => {
    view.daemon.permission = value;
  };
  window.__setConnected = (on) => {
    view.daemon.connected = Boolean(on);
  };
  window.__setSettingsOpen = (on) => {
    // A check that opens the window again owns it: the boot `closed` count is
    // over, or it would close the window the check just opened.
    guideClosing = false;
    settingsOpen = Boolean(on);
  };
  window.__settingsOpen = () => settingsOpen;
  // The daemon's next answer to `view` is the grant: pressing "Kiểm tra lại"
  // asks, and the answer is what repaints the step.
  window.__grantOnRetry = () => {
    window.__granting = true;
  };
  // What the page asked the guide to do: an opened pane is one move, and the
  // guide's own report says whether a bundle exists.
  window.__panes = () => (window.__args || []).filter(([cmd]) => cmd === "open_pane").map(([, args]) => args);
  window.__guideOpens = () => (window.__calls || []).filter((cmd) => cmd === "guide_open").length;
  window.__guideStates = () => (window.__calls || []).filter((cmd) => cmd === "guide_state").length;
  window.__retries = () => (window.__calls || []).filter((cmd) => cmd === "retry_daemon").length;
  window.__clipboard = () =>
    (window.__args || []).filter(([cmd]) => cmd === "clipboard_write").map(([, args]) => args?.text);
  // One command fails the number of times asked (once by default), so a page's
  // handling of a refusal — and of the answer after it — can be seen.
  window.__failNext = (cmd, times = 1) => {
    window.__failing = { cmd, left: Math.max(1, Number(times) || 1) };
  };
  window.__chord = () => view.config.switch_key_status;
  window.__view = () => view;
  window.__setConfig = (key, value) => {
    view.config[key] = value;
  };
  window.__addMacro = (row) => {
    macros.push(row);
  };
  window.__macroKeys = () => macros.map((entry) => entry.key);
  window.__allMacros = () => macros.slice();
  window.__setMacros = (rows) => {
    macros = rows.slice();
  };
  window.__appModes = () => apps.map((entry) => [entry.id, entry.excluded, entry.language]);
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        window.__calls.push(cmd);
        // The recorder's cases read the value a save carried, not only its name.
        (window.__args ||= []).push([cmd, args]);
        if (window.__failing?.cmd === cmd) {
          window.__failing.left -= 1;
          if (window.__failing.left <= 0) window.__failing = null;
          throw new Error("refused for the check");
        }
        switch (cmd) {
          case "macros": return macros;
          case "learned": return window.__noEngine ? null : { words: learned.slice(), unreadable: Boolean(window.__unreadable) };
          case "forget_learned":
            learned = learned.filter((word) => word.text !== args.text);
            window.__unreadable = false;
            return { words: learned.slice(), unreadable: false };
          case "clear_learned":
            learned = [];
            window.__unreadable = false;
            return { words: [], unreadable: false };
          case "apps": return apps;
          case "installed_apps": return installed;
          case "import_macros": return [{ key: "cty", value: "công ty", enabled: true }];
          case "type_text": return { output: "tiếng", word: "tiếng", keys: [] };
          case "convert_text": return { text: "TIẾNG", changed: 3, characters: 5, words: 1, micros: 1 };
          case "export_macros": case "save_text": return "/tmp/out.txt";
          case "open_pane": return "";
          /* The guide's report: the permission as the daemon sees it, the move
           * that is next, the pane it opened and whether there is a bundle to
           * drag. `nobundle=1` is the installed app that is not there, which the
           * page has one card for. */
          /* The daemon's answer to the page's one-second poll. `guideopen=closed`
           * is the window open for the first poll and gone for the next two,
           * which is what the page reads as a closed window. */
          case "guide_state": {
            guidePolls += 1;
            if (guideClosing && guidePolls > 1) settingsOpen = false;
            return {
              permission: view.daemon.permission,
              step: guideStep || (window.__guideDrag ? "switch" : "drag"),
              pane: "accessibility",
              bundle: noBundle ? "" : "/Applications/goKeys.app",
              installed: !noBundle,
              settings_open: settingsOpen,
            };
          }
          case "guide_open":
            window.__guideOpen = true;
            return {
              permission: view.daemon.permission,
              step: guideStep || (window.__guideDrag ? "switch" : "drag"),
              pane: "accessibility",
              bundle: noBundle ? "" : "/Applications/goKeys.app",
              installed: !noBundle,
              settings_open: settingsOpen,
            };
          case "guide_drag":
            if (failDrag) throw new Error("the drag was refused for the check");
            window.__guideDrag = true;
            return null;
          /* The daemon's answer to a fresh look: normally the view as it stands,
           * and the grant once the check has said the next answer is one. */
          case "view":
            if (window.__granting) {
              window.__granting = false;
              view.daemon.connected = true;
              view.daemon.permission = "granted";
            }
            return view;
          /* A closed banner is no longer up: the "Quay lại" row's call follows
           * what is on screen now, not what was opened once. */
          case "guide_close": case "guide_back":
            window.__guideOpen = false;
            return null;
          case "open_link": return null;
          case "retry_daemon": return null;
          case "clipboard_write": return null;
          case "leave_setup": return null;
          case "finish_setup": return { needed: false, done: true };
          case "reset_permission": return { commands: ["tccutil reset Accessibility com.centopw.gokeys"], explanation: "Đã chép lệnh." };
          case "set_macro": {
            const at = macros.findIndex((entry) => entry.key === args.row.key);
            if (at >= 0) macros[at] = args.row;
            else macros.push(args.row);
            return macros.slice();
          }
          case "remove_macro": {
            // The real table removes with swap_remove: the last row moves into
            // the gap. A filter here would hide the index faults it exposes.
            const at = macros.findIndex((entry) => entry.key === args.key);
            if (at >= 0) {
              const last = macros.pop();
              if (at < macros.length) macros[at] = last;
            }
            return macros.slice();
          }
          case "set_macros":
            macros = args.rows.slice();
            return macros.slice();
          case "set_app": {
            const at = apps.findIndex((entry) => entry.id === args.row.id);
            if (at >= 0) apps[at] = args.row;
            else apps = apps.concat([args.row]);
            return apps.slice();
          }
          case "remove_app":
            apps = apps.filter((entry) => entry.id !== args.id);
            return apps.slice();
          case "reset_config": return view;
          case "set_config": {
            // A patch naming a setting the config does not have is refused,
            // as the real merge refuses it: a renamed field must fail here, not
            // look saved because the stub took any key.
            const hasPath = (config, path) => {
              let value = config;
              for (const key of path.split(".")) {
                if (value === null || typeof value !== "object" || !(key in value)) return false;
                value = value[key];
              }
              return true;
            };
            const validate = (value, path) => {
              if (value !== null && typeof value === "object" && !Array.isArray(value)) {
                for (const [key, inner] of Object.entries(value)) {
                  validate(inner, path ? `${path}.${key}` : key);
                }
                return;
              }
              if (!hasPath(view.config, path)) {
                (window.__notSettings ||= []).push(path);
                throw new Error(`${path} is not a setting`);
              }
            };
            for (const [key, value] of Object.entries(args.patch)) validate(value, key);
            // The real app answers a save with the merged document; the probe's
            // next control depends on that (a charset change enables the
            // converter button).
            for (const [key, value] of Object.entries(args.patch)) {
              if (value && typeof value === "object" && !Array.isArray(value)) {
                view.config[key] = Object.assign({}, view.config[key], value);
              } else {
                view.config[key] = value;
              }
            }
            return view;
          }
          case "clipboard_convert": return { text: "x", changed: 1, characters: 1, words: 1, micros: 1 };
          case "resize_panel":
            (window.__heights ||= []).push(args);
            return null;
          case "log": return null;
          default: return view;
        }
      },
    },
    event: {
      // The checks fire the app's own poll event to see what an outside change
      // does to a page that is already open.
      listen: async (name, callback) => {
        (window.__listeners ||= {})[name] = callback;
        return () => {};
      },
    },
  };
})();
