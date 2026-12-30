// The rules the pages depend on, tested without a browser.
//
// `node --test apps/settings/ui/rules.test.js`
const test = require("node:test");
const assert = require("node:assert");
const {
  keepExisting,
  chordBits,
  conflictOf,
  importNeedsQuestion,
  clearDuplicate,
  hotkeyClash,
  patchOf,
  UNSET_CHORD,
} = require("./rules.js");

// The verifier's exact case: table vn=OLD, cty; file vn=NEW, dc. "Giữ mục cũ"
// keeps the person's own shortcut and only adds the file's new key.
test("Giữ mục cũ keeps every existing shortcut and only adds new keys", () => {
  const table = [
    { key: "vn", value: "OLD", enabled: true },
    { key: "cty", value: "công ty", enabled: true },
  ];
  const file = [
    { key: "vn", value: "NEW", enabled: true },
    { key: "dc", value: "được", enabled: true },
  ];
  assert.deepStrictEqual(keepExisting(table, file), [
    { key: "vn", value: "OLD", enabled: true },
    { key: "cty", value: "công ty", enabled: true },
    { key: "dc", value: "được", enabled: true },
  ]);
});

test("Giữ mục cũ adds nothing twice", () => {
  const table = [{ key: "vn", value: "OLD", enabled: true }];
  const merged = keepExisting(table, [
    { key: "vn", value: "NEW", enabled: true },
    { key: "vn", value: "NEWER", enabled: true },
  ]);
  assert.deepStrictEqual(merged, [{ key: "vn", value: "OLD", enabled: true }]);
});

// The verifier's exact case: the untouched default is stored as 0x7A000206, the
// recorder packs ⌥Z as 0x206, and they are the same chord.
const HOTKEYS = { switch_key_status: "Đổi Việt / Anh", convert_hotkey: "Chuyển mã nhanh" };

test("a duplicate with the default ⌥Z is detected", () => {
  const config = { switch_key_status: 0x7a000206, convert_hotkey: 0xfe0000fe };
  assert.strictEqual(chordBits(0x7a000206), chordBits(0x206));
  assert.strictEqual(conflictOf("convert_hotkey", 0x206, HOTKEYS, config), "Đổi Việt / Anh");
});

test("different modifiers are different chords", () => {
  const config = { switch_key_status: 0x7a000206 };
  // ⌃⌥Z is not ⌥Z.
  assert.strictEqual(conflictOf("convert_hotkey", 0x306, HOTKEYS, config), null);
});

test("the beep bit is not part of the chord", () => {
  const config = { switch_key_status: 0x7a000206 };
  assert.strictEqual(chordBits(0x8000 | 0x206), chordBits(0x206));
});

// Both chords unset is the shipped state and is not a clash; a real chord set
// as the "unset" value is the legacy "disabled" marker, which two of them share.
test("the unset chord is not a conflict with itself", () => {
  const config = { switch_key_status: 0xfe0000fe };
  assert.strictEqual(conflictOf("convert_hotkey", 0xfe0000fe, HOTKEYS, config), "Đổi Việt / Anh");
  assert.strictEqual(conflictOf("convert_hotkey", 0, HOTKEYS, config), null);
});

// An empty table gets no question: both answers would write the file's rows.
test("an empty table imports without a question", () => {
  assert.strictEqual(importNeedsQuestion(0), false);
  assert.strictEqual(importNeedsQuestion(1), true);
  assert.strictEqual(importNeedsQuestion(24), true);
});

// The verifier's failing probe: the toggle is the default ⌥Z, ⌥Z was just
// recorded for "Chuyển mã nhanh", and "Bỏ trùng" must clear the chord that was
// just set — resetting the toggle to its default would change nothing.
test("Bỏ trùng clears the convert chord on a default ⌥Z clash", () => {
  const config = { switch_key_status: 0x7a000206, convert_hotkey: 0x206 };
  assert.strictEqual(hotkeyClash(config), true);
  const after = clearDuplicate(config);
  assert.strictEqual(after.convert_hotkey, UNSET_CHORD);
  assert.strictEqual(after.switch_key_status, 0x7a000206);
  // And that outcome really is free of the clash.
  assert.strictEqual(hotkeyClash(after), false);
});

// The person's own toggle, ⌃Space, recorded again for "Chuyển mã nhanh": the
// reset must not move their Việt/Anh key back to ⌥Z.
test("Bỏ trùng leaves a custom toggle alone", () => {
  const config = { switch_key_status: 0x306, convert_hotkey: 0x306 };
  assert.strictEqual(hotkeyClash(config), true);
  const after = clearDuplicate(config);
  assert.strictEqual(after.convert_hotkey, UNSET_CHORD);
  assert.strictEqual(after.switch_key_status, 0x306);
  assert.strictEqual(hotkeyClash(after), false);
});

test("Bỏ trùng writes nothing when nothing clashes", () => {
  assert.strictEqual(clearDuplicate({ switch_key_status: 0x7a000206, convert_hotkey: 0x207 }), null);
  assert.strictEqual(clearDuplicate({}), null);
  // The shipped "no convert chord" state, with the default toggle.
  assert.strictEqual(clearDuplicate({ switch_key_status: 0x7a000206, convert_hotkey: UNSET_CHORD }), null);
  // Two unset markers are the legacy "disabled" pair, not a clash.
  assert.strictEqual(hotkeyClash({ switch_key_status: UNSET_CHORD, convert_hotkey: UNSET_CHORD }), false);
  // A toggle that is switched off clashes with nothing.
  assert.strictEqual(hotkeyClash({ switch_key_status: 0, convert_hotkey: 0 }), false);
});

// The live bug: the window's copy said Unicode tổ hợp while the file said
// Unicode, and the next popup sent the whole old copy back. A save now carries
// the one field the person changed.
test("a save carries only the fields the person changed", () => {
  const base = {
    encoding: "unicode_compound",
    method: "telex",
    convert: { from: "unicode", to: "vni_windows" },
  };
  assert.deepStrictEqual(patchOf(base, { ...base, encoding: "unicode" }), {
    encoding: "unicode",
  });
  // A nested block carries only its own field, so its siblings are not rewritten
  // with whatever the page last saw.
  const nested = { ...base, encoding: "unicode", convert: { from: "tcvn3", to: "vni_windows" } };
  assert.deepStrictEqual(patchOf(base, nested), {
    encoding: "unicode",
    convert: { from: "tcvn3" },
  });
});

test("a save with nothing changed carries nothing", () => {
  const base = { encoding: "unicode", method: "telex", convert: { from: "unicode" } };
  assert.deepStrictEqual(patchOf(base, JSON.parse(JSON.stringify(base))), {});
});
