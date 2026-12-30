/* The rules a page state depends on, with no DOM around them.
 *
 * `node --test` runs this file directly (`rules.test.js` beside it), which is how
 * a chord comparison or an import merge is tested without a browser. app.js
 * includes it with a plain <script> before itself. */

/* The part of a stored chord that says *which keys*: the key byte and the four
 * modifier bits. The default toggle is stored as 0x7A000206 — the same ⌥Z the
 * recorder packs as 0x206 — so comparing whole values misses every duplicate
 * with an untouched default.
 */
const CHORD_BITS = 0x100 | 0x200 | 0x400 | 0x800 | 0xff;

function chordBits(packed) {
  return (packed ?? 0) & CHORD_BITS;
}

function conflictOf(field, packed, hotkeys, config) {
  for (const [other, title] of Object.entries(hotkeys)) {
    if (other === field) continue;
    if (chordBits(config?.[other]) === chordBits(packed)) {
      return title;
    }
  }
  return null;
}

const UNSET_CHORD = 0xfe0000fe;

/* Whether the two goKeys shortcuts hold the same keys.
 *
 * An unset chord is not a chord: 0xFE0000FE is the legacy "disabled" marker,
 * which the recorder never produces, so two of them clash with nothing.
 */
function hotkeyClash(config) {
  const toggle = chordBits(config?.switch_key_status);
  const convert = chordBits(config?.convert_hotkey);
  return toggle !== 0 && toggle !== chordBits(UNSET_CHORD) && toggle === convert;
}

/* What "Bỏ trùng" writes: the quick-convert chord goes and the Việt/Anh toggle
 * keeps whatever the person chose. The toggle is the key they cannot type
 * without and the convert chord is optional, so which one was recorded last
 * does not decide it. Nothing to write when nothing clashes.
 */
function clearDuplicate(config) {
  if (!hotkeyClash(config)) return null;
  return { ...config, convert_hotkey: UNSET_CHORD };
}

/* The smallest change that turns `base` into `next`.
 *
 * A save carries only the fields the person touched, never the window's whole
 * copy: that copy is as old as the last render, and sending it back would undo
 * a change made in the menu bar, by the toggle hotkey or by `gokeysctl` in the
 * meantime. Objects merge key by key (the config's `convert` block); every
 * other value is simply the new one. */
function patchOf(base, next) {
  const patch = {};
  for (const [key, value] of Object.entries(next ?? {})) {
    const before = base?.[key];
    const grouped =
      value !== null &&
      typeof value === "object" &&
      !Array.isArray(value) &&
      before !== null &&
      typeof before === "object" &&
      !Array.isArray(before);
    if (grouped) {
      const nested = patchOf(before, value);
      if (Object.keys(nested).length) patch[key] = nested;
    } else if (JSON.stringify(value) !== JSON.stringify(before)) {
      patch[key] = value;
    }
  }
  return patch;
}

/* "Giữ mục cũ": the person's own shortcuts win on a clash, so the file only
 * contributes keys the table does not already have. */
function keepExisting(current, incoming) {
  const merged = current.slice();
  const known = new Set(merged.map((entry) => entry.key));
  for (const row of incoming) {
    if (known.has(row.key)) continue;
    known.add(row.key);
    merged.push(row);
  }
  return merged;
}


/* Whether importing needs a question at all: with an empty table the file's
 * rows are the whole table either way, so asking would only be a decision with
 * no difference. */
function importNeedsQuestion(currentCount) {
  return currentCount > 0;
}

// `node --test` reads these; a window has no `module` of its own.
if (typeof module !== "undefined") {
  module.exports = {
  CHORD_BITS,
  UNSET_CHORD,
  chordBits,
  clearDuplicate,
  conflictOf,
  hotkeyClash,
  patchOf,
  keepExisting,
  importNeedsQuestion,
};
}
