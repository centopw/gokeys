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
const title = document.getElementById("guide-title");
const note = document.getElementById("guide-note");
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
    return {
      title: "Bật Giám sát đầu vào",
      note: "goKeys còn thiếu quyền này: bật công tắc bên cạnh goKeys trong Giám sát đầu vào.",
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
      note: "Bật công tắc bên cạnh goKeys trong danh sách Trợ năng.",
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
  const words = copy(step);
  title.textContent = words.title;
  note.textContent = problem || words.note;
  // Only one of the two actions is ever on screen: the way back once the grant
  // is in, the way out until then.
  back.hidden = step !== "back";
  close.hidden = step === "back";
  icon.hidden = step === "back";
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

/* Pressing the icon with no drag opens the pane the banner is talking about. */
function activate() {
  advanced = true;
  render();
  invoke("open_pane", { pane: state.pane || "accessibility" }).catch(report);
}

/* The drag itself is AppKit's (`guide_drag`): the page cannot put the bundle on
 * a pasteboard, and a web drag would only carry text. */
function startDrag() {
  const box = icon.getBoundingClientRect();
  problem = "";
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
      render();
    })
    .catch((error) => {
      /* A refusal is the command's own sentence (it answers with the drag it
       * started), and the page stays on the drag step: nothing was added, so
       * nothing may tell the person to switch goKeys on. */
      advanced = false;
      problem =
        typeof error === "string" && error.trim()
          ? error
          : "Không kéo được goKeys: hãy thêm goKeys bằng tay trong Cài đặt hệ thống.";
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
