# goKeys desktop design · Guided Setup A

**Approved reference for new UI work.** Open [preview.html](preview.html) in a
desktop browser from this checkout. It works offline. Use the top row to jump
between states, the moon to change appearance and the bottom menu to pick a
window size. The surrounding English controls belong to the reviewer. The
Vietnamese window inside the frame is the design.

The [current Tauri app](../../../../apps/settings/README.md) still has its own
layout. Follow the reference when a task calls for UI changes. Keep existing
features, shortcut semantics, live status and recovery paths. The older Fluent
mockups one directory up describe a different iteration.

## What to edit

| Need | Owner |
| --- | --- |
| Shared visual values | [tokens.css](tokens.css), loaded directly by the reference |
| Layout, control states and keyframes | [preview.css](preview.css) |
| Focus, menus, navigation and simulated permissions | [preview.js](preview.js) |
| Keycaps, windows, lock, monitor, cup and icons | [illustrations.js](illustrations.js) |
| Shipping UI | [apps/settings/ui](../../../../apps/settings/ui/), especially `look.css`, `reset.css`, `controls.css` and `controls.js` |

Use `var(--gk-text)` for primary copy, `--gk-secondary` for descriptions,
`--gk-accent` for actionable text and `--gk-action` with `--gk-on-action` for
the primary button. Use `--gk-hover` and `--gk-selected` for distinct states.
The explicit preview theme is `data-theme`. The app sets `data-t`. Both are
covered by the tokens. Keep illustration paint and mock macOS colours local.

When implementing a surface, map the approved values into the shared styles
the app bundles and use those variables in both windows. The existing app's
`--on` means accent, while `--onb` is text on the accent. Do not load files
from `docs/` in Tauri. Extend the existing `Menu.attach`, `Menu.set`, `Tip` and
`createRecorder` helpers. The prototype's in-memory actions are examples of
interaction, never a replacement for app commands.

## Layout and type

- Design for desktop. The default window is **980 × 720**, minimum **760 × 560**.
  Keep the illustration on the left at 43% and the controls on the right.
  Compact windows reduce type and gutters without stacking the columns.
  The real menu-bar panel is **348 pt** wide.
- Show one subject and one primary action. Keep the brand and progress above
  the task, with back, skip and continue in a stable footer. Use whitespace
  and hairlines between rows. Reserve stronger surfaces for the composer,
  menus, selected controls and the permission notice.
- Use bundled Be Vietnam Pro at 400, 500 and 600. Body text is 15 px, secondary
  text 13 px and the heading 32 px. At 768 px wide or below, body text is
  14 px and the heading 26 px. Check Vietnamese diacritics, long app names
  and wrapped hints. Prefer short Vietnamese verbs that name the action.

| Measurement | Approved value |
| --- | --- |
| Behavior rows / Settings picker rows / panel rows | 60 / 56 / 50 px minimum |
| Shortcut and dropdown | 34 px face inside a 44 px target |
| Behavior dropdown | 12 px inset on each side and 12 px before the chevron |
| Popup | 12 px from the face, 12 px screen clearance, 8 px inner padding |
| Options | 44 px targets, 10 px inline padding, 4 px between options |
| Keyboard focus | 2 px line on the visible control, soft halo clear of dividers |
| Text buttons | 10 px inline padding with the label on the shared text edge |

## Input and motion

Keep real DOM focus and one visible indicator. Keyboard travel shows a ring.
Pointer clicks keep the ring off buttons. Text entry keeps its caret and focus
cue. A parked pointer must never override keyboard navigation. Restore focus to
the invoking control on dismissal. Preserve drafts, scroll position and open
menus across live status updates. A language shortcut moves focus with the
selection only when that group already has focus.

Use custom listboxes for all dropdowns. Keep the value, active option and
selected checkmark separate. Support arrows, Home/End, Vietnamese typeahead,
Enter/Space, Escape, Tab and Shift+Tab. Escape closes the menu before its
parent. Open upward when needed. Keep labels readable at minimum width.

Use `--gk-feedback` for immediate responses, `--gk-enter` for entrances and
`--gk-move` for travel. Their durations are 140, 240 and 300 ms. The 35 ms
`--gk-stagger` offsets starts. Use `--gk-ease` or `--gk-travel`. Animate
transform and opacity, keep labels legible and avoid repeating a generic
entrance on every page. Respect reduced motion in CSS and JavaScript. Every
final state must be usable with animations disabled.

| State | Expected interaction and motion |
| --- | --- |
| Typing style | Telex and VNI work before permissions. Keys press in sequence to form `ế`. |
| Behavior | Two app windows separate. The accent moves between vowels, language memory changes the rear window and startup changes the power badge. |
| Permissions | The lock closes. Explain local processing and show what is still missing. Deferring keeps local typing available. |
| Mac guide | The goKeys banner points to the drop zone. Drag or activate the icon, then highlight the **off** switch. After enabling, unlock the badge and put **Quay lại goKeys** in the banner. |
| Missing or partial access | Missing: name the missing grant and offer recovery from Settings and the panel. Partial: an OLD goKeys entry in Giám sát đầu vào keeps the letters away while its switch already sits on, so the state is a removal — "Còn một mục cũ cần xoá", press **–**, never add it back, and no screen asks for that permission as a grant. In the product, recheck the daemon's report on return. |
| Ready | The monitor wakes and points to the V/E menu-bar item. Let the user test the shortcut. |
| Optional support | Enter after Ready or reopen via **Ủng hộ goKeys** in Settings. GitHub gets sparks, feedback gets typing dots, coffee gets hearts. Keep skipping easy. Return to the original Settings tab and draft. |
| Donation | The cup settles, the heart pours and steam rises. Leave the code still. The **sample QR cannot transfer money**. Amount entry belongs in the banking app. |
| Menu and Settings | Unfold from the menu-bar icon. Move the sidebar selection behind stationary labels. |

## Verification

Run from the repository root on macOS with Node 20+ and the Xcode command line
tools. The pages run in WebKit, off screen; no browser is needed.

```sh
node apps/settings/check-design.mjs
node apps/settings/check-design.mjs --lowchrome
```

The first command runs offline. It checks token references, native dropdowns
and the fixed sample QR, then drives the preview in compact dark, regular
light and reduced-motion windows. `--static` runs just the source checks.
`--lowchrome` adds both themes at 760 × 560, 980 × 720, 1280 × 800 and
1440 × 900. It uses `LOWCHROME` if set to a CLI path, otherwise
`npx --yes lowchrome@0.3.0`. The first npm run may need network access.

For direct inspection append `?option=A&screen=prefs&theme=dark` to the local
preview URL. Try `mac`, `listed`, `enabled`, `partial`, `monitor`, `monitor-on`,
`missing` and `denied-panel` for permission states. **Partial** is the removal
of an old Input Monitoring entry (`–`), not a second grant; the **Also require
Input Monitoring** switch belongs to the reference, not to the product. The
monitor states are reviewed for the banner and the reference only. Compare open and closed menus
at the same size. Inspect start, midpoint and end of changed motion and read
text over gradients by eye. Lowchrome checks resting states. Investigate
findings without hiding them or adding a baseline.

For **shipping UI changes**, also run the existing app checks on macOS.

```sh
node --test apps/settings/ui/rules.test.js
bash apps/settings/check-layout.sh
bash apps/settings/check-actions.sh
bash apps/settings/check-controls.sh
```

The preview uses the repository's fonts, app icon and shortcut helpers.
Its embedded WebAssembly snapshot runs the goKeys typing test locally.
Settings and grants reset on reload. The GitHub links are real. The mock
system window and [sample QR](sample-vietqr.png) are for review only.
