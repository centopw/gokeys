/* The Mac permission banner: the words, the step the daemon's answer calls
 * for, and the two gestures the person has (drag the app icon into the list,
 * or press it to open the pane). `guide.rs` owns the state machine; this page
 * only draws it and remembers that the person has already touched the icon,
 * which is what turns the first step into the switch step. */

const invoke = (command, args) => window.__TAURI__.core.invoke(command, args);
const report = (error) => invoke("log", { message: `guide: ${error}` }).catch(() => {});

const scheme = matchMedia("(prefers-color-scheme: dark)");
const paintScheme = () => {
  document.documentElement.dataset.t = scheme.matches ? "dark" : "light";
};
paintScheme();
scheme.addEventListener?.("change", paintScheme);

const banner = document.getElementById("banner");
const icon = document.getElementById("icon");
const chip = document.getElementById("chip");
const toggle = document.getElementById("toggle");
const remove = document.getElementById("remove");
const lock = document.getElementById("lock");
const notch = document.getElementById("notch");
const title = document.getElementById("guide-title");
const note = document.getElementById("guide-words");
const again = document.getElementById("again");
const reopen = document.getElementById("reopen");
const back = document.getElementById("back");
const close = document.getElementById("close");

/* The words for the step the page is showing. Title and note are chosen
 * together, because they can disagree: a revoked grant is a switch to turn
 * back on, not a drag, and with no installed bundle the title must not ask for
 * a drag that cannot happen. */
function copy(step) {
  if (step === "back") {
    return {
      title: "Đã bật quyền gõ",
      note: "goKeys đã gõ được trong ứng dụng khác.",
    };
  }
  if (step === "monitor") {
    /* Measured on the person's Mac: Accessibility is on and an OLD goKeys entry
     * in Giám sát đầu vào blocks the letters — its switch already sits on. The
     * move is to take that entry out, never to turn it on or add it back. */
    return {
      title: "Xoá goKeys cũ",
      note: "Chọn goKeys trong danh sách rồi bấm nút –. Không cần thêm lại.",
    };
  }
  if (!state.installed) {
    return {
      title: "Thêm goKeys trong Cài đặt hệ thống",
      note: "Không tìm thấy goKeys.app đã cài: bấm + trong danh sách rồi chọn goKeys.",
    };
  }
  if (state.permission === "revoked-while-running") {
    return {
      title: "Bật lại công tắc của goKeys",
      note: "Quyền vừa bị tắt: bật công tắc bên cạnh goKeys trong danh sách.",
    };
  }
  if (step === "switch") {
    return {
      title: "Bật công tắc của goKeys",
      note: "Bật công tắc bên cạnh goKeys.",
    };
  }
  if (state.permission === "stale-entry") {
    return {
      title: "Kéo goKeys vào danh sách",
      note: "Mục goKeys cũ không còn dùng được sau khi cập nhật: xoá nó khỏi danh sách rồi kéo goKeys vào lại.",
    };
  }
  if (state.permission === "unknown") {
    return {
      title: "Kéo goKeys vào danh sách",
      note: "goKeys chưa chạy nên chưa biết quyền; hướng dẫn tự cập nhật khi goKeys chạy.",
    };
  }
  return {
    title: "Kéo goKeys vào danh sách",
    note: "Trong Cài đặt hệ thống, mở Quyền riêng tư & Bảo mật › Trợ năng rồi kéo biểu tượng sang danh sách.",
  };
}

/* What the daemon last said; the page's own `advanced` flag is the only state
 * it keeps, and the daemon always wins over it. */
let state = { permission: "unknown", step: "drag", pane: "accessibility", installed: false };
let advanced = false;
let dragging = false;
/* A drag that could not start says so until the daemon's answer changes: the
 * poll must not wipe the one sentence explaining the fallback. */
let problem = "";

function shownStep() {
  if (state.step === "drag" && advanced) return "switch";
  return state.step;
}

function render() {
  const step = shownStep();
  banner.dataset.step = step;
  banner.dataset.installed = state.installed ? "1" : "0";
  // The refusal sentence names the reopen button; once the window is back on
  // screen that button is gone, so the sentence that pointed at it goes with
  // it — before the note is written, or one render would still print it.
  if (problem.includes("Mở lại Cài đặt") && state.settings_open !== false) problem = "";
  const words = copy(step);
  title.textContent = words.title;
  note.textContent = problem || words.note;
  // One picture per step, in the same column: the icon to drag into the list,
  // the switch to flip once it is there, the lock that opens when it is granted.
  const drag = step === "drag";
  icon.hidden = !drag;
  chip.hidden = !(drag && state.installed);
  toggle.hidden = step !== "switch";
  remove.hidden = step !== "monitor";
  lock.hidden = step !== "back";
  notch.hidden = step === "back";
  // The switch picture's second move: a drop that landed elsewhere may have
  // put no row in the list, so offer the drag picture back. A refusal already
  // has the note's two lines, and this quiet line would be cut off under it.
  again.hidden = step !== "switch" || problem !== "";
  // The pane is gone (the daemon debounces that, so it is reliable): reopening
  // it is the main action, never a quiet one, and it is never beside the way
  // back once the grant has landed.
  const paneClosed = state.settings_open === false;
  reopen.hidden = step === "back" || !paneClosed;
  // The way back once the grant is in. Closing stays available on every step.
  back.hidden = step !== "back";
}

/* The daemon answers through `guide_state`; it is the only thing that can say
 * the grant landed, so the page asks again while it is visible. */
async function sync() {
  try {
    const next = await invoke("guide_state");
    if (next) {
      if (next.step !== state.step) problem = "";
      state = next;
    }
  } catch (error) {
    report(error);
  }
  render();
}

/* The pane is opened from here for every gesture that wants it: the icon with
 * no drag, and the reopen button for a person who closed System Settings too
 * early. A refusal has to say so on the note line, never quietly do nothing,
 * and it names the control that is actually on screen — on the switch and
 * monitor steps the icon is not drawn, so "bấm biểu tượng" would point at
 * nothing. It answers `false` so the caller keeps the step it was on. */
function openPane() {
  return invoke("open_pane", { pane: state.pane || "accessibility" }).then(
    () => {
      /* An open that worked owns the note: the refusal from an earlier try is
       * not true any more. */
      if (problem) {
        problem = "";
        render();
      }
      return true;
    },
    (error) => {
      problem =
        shownStep() === "drag"
          ? "Không mở được Cài đặt hệ thống. Bấm biểu tượng goKeys thêm một lần nữa."
          : "Không mở được Cài đặt hệ thống. Bấm Mở lại Cài đặt để thử lại.";
      render();
      report(error);
      return false;
    },
  );
}

/* Pressing the icon with no drag opens the pane the banner is talking about.
 * Only a pane that really opened turns the page into the switch step: a
 * refusal leaves the drag picture, where pressing again is the next move. */
async function activate() {
  if (!(await openPane())) return;
  advanced = true;
  problem = "";
  render();
}

/* The drag itself is AppKit's (`guide_drag`): the page cannot put the bundle on
 * a pasteboard, and a web drag would only carry text. */
function startDrag() {
  const box = icon.getBoundingClientRect();
  problem = "";
  /* The lifted icon is the picture of a drag in flight, so it stays up until
   * AppKit answers — started or refused. */
  const settle = () => icon.classList.remove("dragging");
  icon.classList.add("dragging");
  return invoke("guide_drag", {
    x: box.left,
    y: innerHeight - box.bottom,
    width: box.width,
    height: box.height,
  })
    .then(() => {
      /* Only a drag that actually started turns the page into the switch step:
       * the entry is in the list now, so the next move is the switch. */
      advanced = true;
      settle();
      render();
    })
    .catch((error) => {
      /* A refusal is the command's own sentence (it answers with the drag it
       * started), and the page stays on the drag step: nothing was added, so
       * nothing may tell the person to switch goKeys on. */
      advanced = false;
      settle();
      problem = "Không kéo được goKeys. Bấm biểu tượng goKeys để mở Cài đặt hệ thống.";
      render();
      report(error);
    });
}

/* A press becomes a drag only after the pointer moves: a plain click must stay
 * a click, because that is how the pane opens. */
let press = null;

icon.addEventListener("pointerdown", (event) => {
  if (event.button !== 0) return;
  press = { x: event.clientX, y: event.clientY };
  dragging = false;
});

icon.addEventListener("pointermove", (event) => {
  // Nothing to drag when the bundle is not installed: the click opens the pane.
  if (!press || dragging || !state.installed) return;
  if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < 4) return;
  press = null;
  dragging = true;
  startDrag();
});

const release = () => {
  press = null;
};
icon.addEventListener("pointerup", release);
icon.addEventListener("pointercancel", release);

icon.addEventListener("click", () => {
  if (dragging) {
    // The click that ends a drag is not a press: the drag already advanced the
    // step and System Settings has the icon.
    dragging = false;
    return;
  }
  activate();
});

reopen.addEventListener("click", () => {
  openPane();
});
/* A drop can end anywhere: the person who put the icon somewhere else gets
 * the drag picture back, with its icon and its hint, instead of a switch that
 * may not exist yet. */
again.addEventListener("click", () => {
  advanced = false;
  problem = "";
  render();
});
back.addEventListener("click", () => invoke("guide_back").catch(report));
close.addEventListener("click", () => invoke("guide_close").catch(report));

/* The window is kept between uses and only hidden, so a reopen starts at the
 * step the daemon's answer calls for, not at the one the last person left. */
document.addEventListener("visibilitychange", () => {
  if (document.hidden) return;
  advanced = false;
  problem = "";
  sync();
});

render();
sync();
setInterval(() => {
  if (!document.hidden) sync();
}, 700);
