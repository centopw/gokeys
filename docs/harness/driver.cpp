//
//  driver.cpp - VieKeys harness: headless driver + golden oracle for the
//  OpenKey C++ input engine (Sources/OpenKey/engine).
//
//  What it does
//  ------------
//  Feeds a keystroke sequence through the engine's real entry point
//
//      vKeyHandleEvent(vKeyEvent::Keyboard, vKeyEventState::KeyDown,
//                      keycode, capsStatus, otherControlKey)
//
//  and applies the resulting vKeyHookState exactly the way the macOS host
//  (Sources/OpenKey/macOS/ModernKey/OpenKey.mm) does: delete
//  `backspaceCount` characters, then insert `newCharCount` characters from
//  `charData[newCharCount-1] .. charData[0]`, then - for vRestore /
//  vRestoreAndStartNewSession - replay the current key, and for
//  vReplaceMaro - delete `macroKey.size()` characters and insert
//  `macroData`. When the engine answers vDoNothing the original keystroke
//  reaches the host untouched, so the key's own character is appended.
//
//  The "screen" is a list of characters (one per inserted grapheme cell), so
//  a backspace removes exactly one character - the same unit the engine
//  counts in backspaceCount.
//
//  Usage
//  -----
//    driver --regen  [--out FILE]   rewrite the golden file (only on purpose)
//    driver --verify [--golden FILE] compare the live engine against the file
//    driver --print  [--only SUBSTR] dump the cases as JSON on stdout
//
//  Key-token grammar (field "keys" of every case, tokens separated by spaces)
//  ------------------------------------------------------------------------
//    a  A  .  ,  ;  '  /  -  =  `  [  ]  \   a single printable character;
//                                            upper case means Shift
//    sp      space              bs     backspace (KEY_DELETE)
//    ret     Return (36)        enter  Enter/keypad (76)
//    tab     Tab                esc    Escape
//    lt rt up dn   arrow keys (word-break keys)
//    ^x      caps lock on for this key ('^a' -> A, capsStatus = 2)
//    ctl:x   the key with another control key held (otherControlKey = true)
//
//  out_hex is the canonical expectation: the bytes the host sends, in order.
//  For code tables 0 (Unicode) and 3 (Unicode compound) those are UTF-8
//  bytes; for 1/2/4 (TCVN3, VNI Windows, CP1258) they are the raw single
//  bytes of the legacy charset. out_text is a display rendering only (for the
//  legacy tables every byte is shown as U+00XX).
//

#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>
#include <map>
#include <set>
#include <fstream>
#include <sstream>

#include "Engine.h"
#include "Macro.h"
#include "Vietnamese.h"

// the engine's output channel: defined in Engine.cpp, not declared in a header
extern vKeyHookState HookState;

// ---------------------------------------------------------------------------
// case configuration / flags
// ---------------------------------------------------------------------------

enum : unsigned {
    F_FREE_MARK      = 1u << 0,  // vFreeMark = 1
    F_NO_SPELL       = 1u << 1,  // vCheckSpelling = 0
    F_OLD_ORTHO      = 1u << 2,  // vUseModernOrthography = 0
    F_QUICK_TELEX    = 1u << 3,  // vQuickTelex = 1
    F_RESTORE_WRONG  = 1u << 4,  // vRestoreIfWrongSpelling = 1
    F_ALLOW_ZFWJ     = 1u << 5,  // vAllowConsonantZFWJ = 1
    F_QUICK_START    = 1u << 6,  // vQuickStartConsonant = 1
    F_QUICK_END      = 1u << 7,  // vQuickEndConsonant = 1
    F_UPPER_FIRST    = 1u << 8,  // vUpperCaseFirstChar = 1
    F_NO_MACRO       = 1u << 9,  // vUseMacro = 0
    F_AUTOCAPS_MACRO = 1u << 10, // vAutoCapsMacro = 1
    F_CAPS_LOCK      = 1u << 11  // every key arrives with capsStatus = 2
};

struct CaseConfig {
    int inputType = 0;
    int codeTable = 0;
    int freeMark = 0;
    int checkSpelling = 1;
    int modernOrthography = 1;
    int quickTelex = 0;
    int restoreIfWrongSpelling = 0;
    int allowConsonantZFWJ = 0;
    int quickStartConsonant = 0;
    int quickEndConsonant = 0;
    int useMacro = 1;
    int upperCaseFirstChar = 0;
    int autoCapsMacro = 0;
    int capsLock = 0;
    std::string macroKey;    // optional: one macro definition per case
    std::string macroValue;
};

struct Vec {
    std::string id;
    std::string keys;
    CaseConfig cfg;
};

static CaseConfig configFromFlags(unsigned flags) {
    CaseConfig c;
    c.freeMark               = (flags & F_FREE_MARK) ? 1 : 0;
    c.checkSpelling          = (flags & F_NO_SPELL) ? 0 : 1;
    c.modernOrthography      = (flags & F_OLD_ORTHO) ? 0 : 1;
    c.quickTelex             = (flags & F_QUICK_TELEX) ? 1 : 0;
    c.restoreIfWrongSpelling = (flags & F_RESTORE_WRONG) ? 1 : 0;
    c.allowConsonantZFWJ     = (flags & F_ALLOW_ZFWJ) ? 1 : 0;
    c.quickStartConsonant    = (flags & F_QUICK_START) ? 1 : 0;
    c.quickEndConsonant      = (flags & F_QUICK_END) ? 1 : 0;
    c.upperCaseFirstChar     = (flags & F_UPPER_FIRST) ? 1 : 0;
    c.useMacro               = (flags & F_NO_MACRO) ? 0 : 1;
    c.autoCapsMacro          = (flags & F_AUTOCAPS_MACRO) ? 1 : 0;
    c.capsLock               = (flags & F_CAPS_LOCK) ? 1 : 0;
    return c;
}

// ---------------------------------------------------------------------------
// character rendering: engine data unit -> bytes the host types
// ---------------------------------------------------------------------------

static std::string utf8Of(uint32_t cp) {
    std::string out;
    if (cp < 0x80) {
        out.push_back((char)cp);
    } else if (cp < 0x800) {
        out.push_back((char)(0xC0 | (cp >> 6)));
        out.push_back((char)(0x80 | (cp & 0x3F)));
    } else if (cp < 0x10000) {
        out.push_back((char)(0xE0 | (cp >> 12)));
        out.push_back((char)(0x80 | ((cp >> 6) & 0x3F)));
        out.push_back((char)(0x80 | (cp & 0x3F)));
    } else {
        out.push_back((char)(0xF0 | (cp >> 18)));
        out.push_back((char)(0x80 | ((cp >> 12) & 0x3F)));
        out.push_back((char)(0x80 | ((cp >> 6) & 0x3F)));
        out.push_back((char)(0x80 | (cp & 0x3F)));
    }
    return out;
}

// Mirrors OpenKey.mm SendKeyCode()/SendNewCharString() for one charData unit.
static std::string renderUnit(Uint32 data) {
    if (data & PURE_CHARACTER_MASK)
        return utf8Of(data & 0xFFFF);

    if (!(data & CHAR_CODE_MASK)) {
        // raw keycode: the host replays a key event and the keyboard layout
        // turns it back into a character
        Uint16 ch = keyCodeToCharacter(data);
        return ch ? utf8Of(ch) : std::string();
    }

    Uint32 c = data & 0xFFFF;
    switch (vCodeTable) {
        case 0: // Unicode: one UTF-16 unit
            return utf8Of(c);
        case 3: { // Unicode compound: base char + optional combining mark
            Uint16 base = (Uint16)(c & 0x1FFF);
            Uint16 mark = (Uint16)(c >> 13);
            std::string out = utf8Of(base);
            if (mark > 0)
                out += utf8Of(_unicodeCompoundMark[mark - 1]);
            return out;
        }
        case 1: case 2: case 4: { // 1-byte legacy charsets (low byte first)
            std::string out;
            Uint8 lo = (Uint8)(c & 0xFF);
            Uint8 hi = (Uint8)((c >> 8) & 0xFF);
            out.push_back((char)lo);
            if (hi > 32)
                out.push_back((char)hi);
            return out;
        }
        default:
            return utf8Of(c);
    }
}

// ---------------------------------------------------------------------------
// screen model
// ---------------------------------------------------------------------------

struct Screen {
    std::string bytes;
    std::vector<size_t> cells; // start offset of every character

    void clear() { bytes.clear(); cells.clear(); }
    void push(const std::string& s) {
        if (s.empty()) return;
        cells.push_back(bytes.size());
        bytes += s;
    }
    void backspace() {
        if (cells.empty()) return;
        bytes.resize(cells.back());
        cells.pop_back();
    }
    size_t count() const { return cells.size(); }
};

// ---------------------------------------------------------------------------
// key tokens -> events
// ---------------------------------------------------------------------------

struct Event {
    Uint16 code = 0;
    Uint8 caps = 0;
    bool ctl = false;
};

struct SpecialKey { const char* name; Uint16 code; };

static const SpecialKey kSpecialKeys[] = {
    {"sp", KEY_SPACE}, {"bs", KEY_DELETE}, {"ret", KEY_RETURN}, {"enter", KEY_ENTER},
    {"tab", KEY_TAB}, {"esc", KEY_ESC}, {"lt", KEY_LEFT}, {"rt", KEY_RIGHT},
    {"up", KEY_UP}, {"dn", KEY_DOWN},
};

static bool charToken(const std::string& body, Event& ev) {
    if (body.size() != 1) return false;
    Uint32 key = (Uint32)(Uint8)body[0];
    std::map<Uint32, Uint32>::iterator it = _characterMap.find(key);
    if (it == _characterMap.end()) return false;
    ev.code = (Uint16)(it->second & CHAR_MASK);
    ev.caps = (it->second & CAPS_MASK) ? 1 : 0;
    return true;
}

static bool parseToken(const std::string& token, Event& ev) {
    ev = Event();
    if (token.empty()) return false;

    std::string body = token;
    if (body.compare(0, 4, "ctl:") == 0) {
        ev.ctl = true;
        body = body.substr(4);
    }
    if (!body.empty() && body[0] == '^') {
        ev.caps = 2; // caps lock
        body = body.substr(1);
        if (body.size() == 1 && body[0] >= 'A' && body[0] <= 'Z')
            body[0] = (char)(body[0] - 'A' + 'a');
    }

    for (size_t i = 0; i < sizeof(kSpecialKeys) / sizeof(kSpecialKeys[0]); i++) {
        if (body == kSpecialKeys[i].name) {
            ev.code = kSpecialKeys[i].code;
            // a special key under another control key is still that key
            return true;
        }
    }
    return charToken(body, ev);
}

static std::vector<Event> eventsOf(const Vec& v) {
    std::vector<Event> out;
    std::istringstream in(v.keys);
    std::string token;
    while (in >> token) {
        Event ev;
        if (!parseToken(token, ev)) {
            std::fprintf(stderr, "harness: case %s: bad key token '%s'\n",
                         v.id.c_str(), token.c_str());
            std::exit(2);
        }
        if (v.cfg.capsLock && ev.caps == 0)
            ev.caps = 2; // caps lock on: every key carries AlphaShift
        out.push_back(ev);
    }
    return out;
}

// what the host inserts when the engine passes the key through untouched
static std::string literalOf(const Event& ev) {
    if (ev.ctl) return std::string();
    switch (ev.code) {
        case KEY_DELETE: return std::string(); // handled as a deletion
        case KEY_RETURN:
        case KEY_ENTER:  return "\n";
        case KEY_TAB:    return "\t";
        default: break;
    }
    Uint16 ch = keyCodeToCharacter(ev.code | (ev.caps ? CAPS_MASK : 0));
    return ch ? utf8Of(ch) : std::string();
}

// ---------------------------------------------------------------------------
// running one case
// ---------------------------------------------------------------------------

static void applyConfig(const CaseConfig& c) {
    vInputType                = c.inputType;
    vCodeTable                = c.codeTable;
    vFreeMark                 = c.freeMark;
    vCheckSpelling            = c.checkSpelling;
    vUseModernOrthography     = c.modernOrthography;
    vQuickTelex               = c.quickTelex;
    vRestoreIfWrongSpelling   = c.restoreIfWrongSpelling;
    vAllowConsonantZFWJ       = c.allowConsonantZFWJ;
    vQuickStartConsonant      = c.quickStartConsonant;
    vQuickEndConsonant        = c.quickEndConsonant;
    vUseMacro                 = c.useMacro;
    vUpperCaseFirstChar       = c.upperCaseFirstChar;
    vAutoCapsMacro            = c.autoCapsMacro;
}

static void feed(const Event& ev, Screen& sc) {
    vKeyHandleEvent(vKeyEvent::Keyboard, vKeyEventState::KeyDown,
                    ev.code, ev.caps, ev.ctl);

    switch (HookState.code) {
        case vDoNothing: {
            if (ev.ctl) return; // a control chord types nothing
            if (ev.code == KEY_DELETE) { sc.backspace(); return; }
            sc.push(literalOf(ev));
            return;
        }
        case vWillProcess:
        case vRestore:
        case vRestoreAndStartNewSession: {
            for (int i = 0; i < HookState.backspaceCount; i++)
                sc.backspace();
            for (int i = HookState.newCharCount - 1; i >= 0; i--)
                sc.push(renderUnit(HookState.charData[i]));
            if (HookState.code != vWillProcess)
                sc.push(literalOf(ev)); // the host replays the current key
            if (HookState.code == vRestoreAndStartNewSession)
                startNewSession();
            return;
        }
        case vReplaceMaro: {
            // the host deletes backspaceCount characters (== macroKey.size()
            // at lookup time; hMacroKey may already be cleared by the engine)
            for (int i = 0; i < HookState.backspaceCount; i++)
                sc.backspace();
            for (size_t i = 0; i < HookState.macroData.size(); i++)
                sc.push(renderUnit(HookState.macroData[i]));
            sc.push(literalOf(ev)); // the host replays the word-break key
            return;
        }
        default:
            return;
    }
}

struct Result {
    std::string outHex;
    std::string outText;
    size_t cells = 0;
};

static bool gTrace = false;

static Result runCase(const Vec& v) {
    applyConfig(v.cfg);

    initMacroMap(NULL, 0); // clear the macro table (Macro.cpp global)
    if (!v.cfg.macroKey.empty())
        addMacro(v.cfg.macroKey, v.cfg.macroValue);

    vKeyInit(); // resets _index, _stateIndex, typing history
    // the host's own "start a new session" reset (OpenKey.mm onMouseDown)
    vKeyHandleEvent(vKeyEvent::Mouse, vKeyEventState::MouseDown, 0);

    Screen sc;
    std::vector<Event> events = eventsOf(v);
    if (gTrace) std::fprintf(stderr, "--- %s  keys=%s\n", v.id.c_str(), v.keys.c_str());
    for (size_t i = 0; i < events.size(); i++) {
        feed(events[i], sc);
        if (gTrace) {
            std::fprintf(stderr,
                         "  key %3u caps %u ctl %u -> code %u bs %u nc %u ext %u | screen '%s'\n",
                         (unsigned)events[i].code, (unsigned)events[i].caps,
                         events[i].ctl ? 1u : 0u,
                         (unsigned)HookState.code, (unsigned)HookState.backspaceCount,
                         (unsigned)HookState.newCharCount, (unsigned)HookState.extCode,
                         sc.bytes.c_str());
        }
    }

    Result r;
    r.cells = sc.count();
    static const char* hex = "0123456789abcdef";
    for (size_t i = 0; i < sc.bytes.size(); i++) {
        unsigned char b = (unsigned char)sc.bytes[i];
        if (i) r.outHex.push_back(' ');
        r.outHex.push_back(hex[b >> 4]);
        r.outHex.push_back(hex[b & 0xF]);
    }

    if (vCodeTable == 1 || vCodeTable == 2 || vCodeTable == 4) {
        // legacy 1-byte charset: show every byte as U+00XX
        for (size_t i = 0; i < sc.bytes.size(); i++)
            r.outText += utf8Of((unsigned char)sc.bytes[i]);
    } else {
        r.outText = sc.bytes;
    }
    return r;
}

// ---------------------------------------------------------------------------
// vector set
// ---------------------------------------------------------------------------

static const char* inputTypeName(int t) {
    switch (t) {
        case 0: return "telex";
        case 1: return "vni";
        case 2: return "simple_telex_1";
        case 3: return "simple_telex_2";
    }
    return "unknown";
}

static const char* codeTableName(int t) {
    switch (t) {
        case 0: return "unicode";
        case 1: return "tcvn3";
        case 2: return "vni_windows";
        case 3: return "unicode_compound";
        case 4: return "cp1258";
    }
    return "unknown";
}

// "a s sp bs" from "as sp bs": multi-character tokens that are not a special
// key name are split into single keystrokes, so a word can be written plainly.
static std::string expandKeys(const std::string& keys) {
    std::istringstream in(keys);
    std::string token, out;
    Event probe;
    while (in >> token) {
        std::vector<std::string> parts;
        if (parseToken(token, probe))
            parts.push_back(token);
        else
            for (size_t i = 0; i < token.size(); i++)
                parts.push_back(std::string(1, token[i]));
        for (size_t i = 0; i < parts.size(); i++) {
            if (!out.empty()) out.push_back(' ');
            out += parts[i];
        }
    }
    return out;
}

static void add(std::vector<Vec>& vs, const std::string& id, const std::string& keys,
                int inputType = 0, unsigned flags = 0, int codeTable = 0) {
    Vec v;
    v.id = id;
    v.keys = expandKeys(keys);
    v.cfg = configFromFlags(flags);
    v.cfg.inputType = inputType;
    v.cfg.codeTable = codeTable;
    vs.push_back(v);
}

static void addMacroCase(std::vector<Vec>& vs, const std::string& id, const std::string& keys,
                            unsigned flags, const std::string& key, const std::string& value) {
    Vec v;
    v.id = id;
    v.keys = expandKeys(keys);
    v.cfg = configFromFlags(flags);
    v.cfg.macroKey = key;
    v.cfg.macroValue = value;
    vs.push_back(v);
}

// "a s" from a key string written without spaces
static std::string spread(const std::string& s) {
    std::string out;
    for (size_t i = 0; i < s.size(); i++) {
        if (i) out.push_back(' ');
        out.push_back(s[i]);
    }
    return out;
}

static const char* kMarkKeys[5] = {"s", "f", "r", "x", "j"};
static const char* kMarkNames[5] = {"sac", "huyen", "hoi", "nga", "nang"};

static std::vector<Vec> buildVectors() {
    std::vector<Vec> vs;

    // ---- Telex: the five marks on every single vowel -----------------------
    {
        const char* vowels[] = {"a", "e", "i", "o", "u", "y"};
        for (int vi = 0; vi < 6; vi++)
            for (int mi = 0; mi < 5; mi++) {
                std::string id = std::string("telex.tone.") + vowels[vi] + "." + kMarkNames[mi];
                add(vs, id, spread(std::string(vowels[vi]) + kMarkKeys[mi]));
            }
    }

    // ---- Telex: upper case (Shift) ----------------------------------------
    {
        const char* list[] = {"As", "Af", "Ar", "Ax", "Aj", "Os", "Us", "Es", "Is", "Ys"};
        for (int i = 0; i < 10; i++)
            add(vs, std::string("telex.upper.") + list[i], spread(list[i]));
    }

    // ---- Telex: diacritic keys and their escapes --------------------------
    {
        const char* list[] = {"aa", "aaa", "aaaa", "ee", "eee", "oo", "ooo", "dd", "ddd", "dddd",
                              "aw", "aww", "ow", "oww", "uw", "uww", "w", "ww", "www",
                              "[", "]", "[[", "]]"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.diacritic.") + list[i], spread(list[i]));
    }

    // ---- Telex: diacritic + mark ------------------------------------------
    {
        const char* list[] = {"aas", "aaf", "aar", "aax", "aaj", "aws", "awf", "awr", "awx", "awj",
                              "ees", "eef", "eer", "oos", "oof", "ows", "owf", "uws", "uwf",
                              "aass", "aaws", "oows", "uwws"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.mark.") + list[i], spread(list[i]));
    }

    // ---- VNI: digits 1..5 as marks ---------------------------------------
    {
        const char* vowels[] = {"a", "e", "i", "o", "u", "y"};
        for (int vi = 0; vi < 6; vi++)
            for (int mi = 0; mi < 5; mi++) {
                std::string id = std::string("vni.tone.") + vowels[vi] + "." + kMarkNames[mi];
                std::string keys = std::string(vowels[vi]) + (char)('1' + mi);
                add(vs, id, spread(keys), 1);
            }
    }

    // ---- VNI: 6/7/8/9 modifiers and combinations --------------------------
    {
        const char* list[] = {"a6", "a61", "a62", "a63", "a64", "a65", "a8", "a81", "a85",
                              "e6", "e61", "o6", "o61", "o7", "o71", "u7", "u71", "d9", "d9i"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("vni.mod.") + list[i], spread(list[i]), 1);
    }

    // ---- Simple Telex 1 / 2 ----------------------------------------------
    {
        const char* list[] = {"as", "aas", "aw", "ws", "dds", "aasz"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++) {
            add(vs, std::string("simple1.") + list[i], spread(list[i]), 2);
            add(vs, std::string("simple2.") + list[i], spread(list[i]), 3);
        }
    }

    // ---- vowel clusters + mark -------------------------------------------
    {
        const char* clusters[] = {"ie", "uo", "uye", "oa", "oe", "uy", "uya", "uyu", "oai", "oao",
                                  "oay", "oeo", "uou", "yeu", "ai", "ao", "au", "ay", "eo", "eu",
                                  "oi", "ua", "ui", "io", "ia", "iu"};
        for (size_t i = 0; i < sizeof(clusters) / sizeof(clusters[0]); i++)
            for (int m = 0; m < 2; m++) { // sac, nga
                std::string id = std::string("telex.cluster.") + clusters[i] + "." + kMarkNames[m];
                add(vs, id, spread(std::string(clusters[i]) + kMarkKeys[m]));
            }
    }

    // ---- vowel cluster + end consonant + mark ----------------------------
    {
        const char* list[] = {"oans", "oangs", "oanhj", "uynhs", "uychs", "iets", "uocs", "uongs",
                              "yeus", "uouj", "iems", "ieps", "uoms", "uayj", "uyas"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.clusterEnd.") + list[i], spread(list[i]));
    }

    // ---- w: u-horn, standalone ư, and the ambiguity with tone letters -----
    {
        const char* list[] = {"w", "ws", "wj", "wf", "wr", "wx", "wa", "wi", "wu", "we", "wo",
                              "wy", "uw", "uws", "uwa", "uwi", "aw", "aws", "ow", "ows",
                              "uow", "uows", "uowf", "uowj", "thuongw", "hw", "hws",
                              "was", "qwa", "qua", "quas", "quan", "quays", "quyeens"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.w.") + list[i], spread(list[i]));
    }

    // ---- undo: z removes the mark, a duplicate mark restores the word ---
    {
        const char* list[] = {"asz", "aszz", "ass", "aass", "awa", "awaw", "oiz", "oosz"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.undo.") + list[i], spread(list[i]), 0, 0);
    }

    // ---- doubled letters: escape behaviour -------------------------------
    {
        const char* list[] = {"aa", "aaa", "aaaa", "ee", "eee", "oo", "ooo", "dd", "ddd", "dddd",
                              "ss", "ff", "jj", "xx", "rr", "zz", "[[", "]]", "--", "aaw",
                              "oow", "uuw", "tt", "aasj"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.double.") + list[i], spread(list[i]));
    }

    // ---- z / f / j / w as consonants (vAllowConsonantZFWJ) ----------------
    {
        const char* list[] = {"z", "za", "zas", "f", "fa", "fas", "j", "ja", "wz"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.zfwj.") + list[i], spread(list[i]), 0, F_ALLOW_ZFWJ);
        const char* plain[] = {"z", "za", "fa", "ja", "wa"};
        for (size_t i = 0; i < sizeof(plain) / sizeof(plain[0]); i++)
            add(vs, std::string("telex.nozfwj.") + plain[i], spread(plain[i]));
    }

    // ---- words that spell-check refuses to transform ---------------------
    {
        const char* list[] = {"test", "fast", "asdf", "text", "nguyen", "hello", "word", "format"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.literal.") + list[i], spread(list[i]));
    }

    // ---- upper case / mixed case words -----------------------------------
    {
        const char* list[] = {"Vieetj", "VIEETJ", "vIeetj", "NguYeen", "DD", "Dd", "dD", "DDD",
                              "Tieengs", "HOA", "HoA", "Aa", "AA"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("telex.case.") + list[i], spread(list[i]));
        add(vs, "telex.case.caplock.hoa", spread("hoa") + " s", 0, F_CAPS_LOCK);
        add(vs, "telex.case.caplock.vieetj", spread("vieetj"), 0, F_CAPS_LOCK);
        add(vs, "telex.case.caplock.ddi", spread("ddi"), 0, F_CAPS_LOCK);
    }

    // ---- backspace / retype / undo ---------------------------------------
    {
        const char* list[] = {"as bs", "a bs s", "as bs s", "a bs bs", "as bs bs",
                              "aw bs s", "as bs f", "aw bs bs s", "dd bs", "dd bs d",
                              "aaa bs", "vieet bs j", "vieetj bs", "tieengs bs",
                              "a bs bs as", "as sp bs", "as sp bs s", "a s bs s",
                              "vieetj bs bs bs"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("seq.backspace.") + (char)('a' + (int)i), list[i]);
    }

    // ---- word boundaries -------------------------------------------------
    {
        struct L { const char* id; const char* keys; };
        const L list[] = {
            {"space", "a s sp a s"},
            {"dot", "a s ."},
            {"comma", "a s ,"},
            {"return", "a s ret a s"},
            {"tab", "a s tab a s"},
            {"doubleSpace", "a s sp sp a s"},
            {"semicolon", "a s ;"},
            {"slash", "a s /"},
            {"minus", "a s - a s"},
            {"quote", "a s '"},
            {"ddSpace", "d d sp d d"},
            {"spaceBackspace", "a s sp bs"},
            {"dotSpace", "a s . sp a s"},
        };
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("boundary.") + list[i].id, list[i].keys);
    }

    // ---- spell checking off ---------------------------------------------
    {
        const char* list[] = {"vieetj", "test", "asdf", "z", "w", "ddi", "aas", "nguyenx",
                              "q ua", "wws"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("nospell.") + (char)('a' + (int)i), spread(list[i]), 0, F_NO_SPELL);
    }

    // ---- vRestoreIfWrongSpelling ----------------------------------------
    {
        // force-checked at the break key: a vowel cluster the engine does not
        // know ("ie", "uya", "uou", "yeu") makes it undo the whole word
        const char* list[] = {"as sp", "vieetj sp", "test sp", "ddi sp", "aw sp", "as .",
                              "vieetj ,", "nguyeenx sp", "ies sp", "uyas sp", "uouj sp",
                              "yeus sp", "ie sp", "uo sp"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("restore.") + (char)('a' + (int)i), list[i], 0, F_RESTORE_WRONG);
    }

    // ---- consonant-only words -------------------------------------------
    {
        const char* list[] = {"ng", "th", "tr", "ngh", "ch", "nh", "kh", "ph", "gi", "qu",
                              "g", "c", "b", "nghing", "trch"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("consonant.") + list[i], spread(list[i]));
    }

    // ---- output code tables ---------------------------------------------
    {
        const char* list[] = {"as", "vieetj", "aas", "dd"};
        for (int t = 0; t < 5; t++)
            for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++) {
                std::string id = std::string("code.") + codeTableName(t) + "." + list[i];
                add(vs, id, spread(list[i]), 0, 0, t);
            }
        // VNI code table with VNI input
        add(vs, "code.vni_windows.vniTone", spread("a1"), 1, 0, 2);
        add(vs, "code.unicode_compound.vniTone", spread("a1"), 1, 0, 3);
    }

    // ---- vQuickTelex -----------------------------------------------------
    {
        const char* list[] = {"cc", "gg", "kk", "nn", "qq", "pp", "tt", "uu", "CC",
                              "ccs", "nng", "tinhtrang"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("quicktelex.") + list[i], spread(list[i]), 0, F_QUICK_TELEX);
    }

    // ---- vFreeMark (mark where it was typed, no late re-arranging) ------
    {
        // the mark is typed on the first vowel and later letters would let
        // checkGrammar move it; vFreeMark = 1 keeps it where the user put it
        const char* list[] = {"osa", "usy", "eso", "ase", "uay", "oai", "uye", "tiengs"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++) {
            add(vs, std::string("freemark.on.") + list[i], spread(list[i]), 0, F_FREE_MARK);
            add(vs, std::string("freemark.off.") + list[i], spread(list[i]));
        }
    }

    // ---- modern vs old orthography (mark placement on oa/oe/uy...) ------
    {
        const char* list[] = {"hoas", "thuys", "oas", "oes", "uys", "hoaj", "quys", "gias",
                              "thuyj", "hoasj", "khoes", "toas"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++) {
            add(vs, std::string("ortho.modern.") + list[i], spread(list[i]));
            add(vs, std::string("ortho.old.") + list[i], spread(list[i]), 0, F_OLD_ORTHO);
        }
    }

    // ---- d-stroke --------------------------------------------------------
    {
        const char* list[] = {"ddi", "ddo", "dda", "dd sp", "dDi", "ddi sp"};
        for (size_t i = 0; i < sizeof(list) / sizeof(list[0]); i++)
            add(vs, std::string("dstroke.") + (char)('a' + (int)i), list[i]);
    }

    // ---- quick start / quick end consonant ------------------------------
    // both only fire on a word-break key (space or , . / ; ' \ - =), never
    // while the word is still being typed
    {
        add(vs, "quickstart.fanh", "f a n h sp", 0, F_QUICK_START);
        add(vs, "quickstart.jang", "j a n g ,", 0, F_QUICK_START);
        add(vs, "quickstart.wen", "w e n sp", 0, F_QUICK_START);
        add(vs, "quickstart.noBreak", "f a n h", 0, F_QUICK_START);
        add(vs, "quickstart.off.fanh", "f a n h sp");
        add(vs, "quickend.hag", "h a g sp", 0, F_QUICK_END);
        add(vs, "quickend.vih", "v i h .", 0, F_QUICK_END);
        add(vs, "quickend.bak", "b a k sp", 0, F_QUICK_END);
        add(vs, "quickend.off.hag", "h a g sp");
        add(vs, "quickboth.fanh", "f a n h sp", 0, F_QUICK_START | F_QUICK_END);
        add(vs, "quickboth.vih", "f a v i h sp", 0, F_QUICK_START | F_QUICK_END);
    }

    // ---- vUpperCaseFirstChar -------------------------------------------
    {
        add(vs, "upperfirst.dot", "a s . sp a s", 0, F_UPPER_FIRST);
        add(vs, "upperfirst.return", "a s ret a s", 0, F_UPPER_FIRST);
        add(vs, "upperfirst.word", "h e l l o . sp w o r d", 0, F_UPPER_FIRST);
        add(vs, "upperfirst.double", "a . sp b . sp c", 0, F_UPPER_FIRST);
        add(vs, "upperfirst.off", "a s . sp a s");
    }

    // ---- macro ----------------------------------------------------------
    {
        addMacroCase(vs, "macro.plain", "b t w sp", 0, "btw", "by the way");
        addMacroCase(vs, "macro.comma", "b t w ,", 0, "btw", "by the way");
        addMacroCase(vs, "macro.autocaps.Title", "B t w sp", F_AUTOCAPS_MACRO, "btw", "by the way");
        addMacroCase(vs, "macro.autocaps.UPPER", "B T W sp", F_AUTOCAPS_MACRO, "btw", "by the way");
        addMacroCase(vs, "macro.noautocaps.Title", "B t w sp", 0, "btw", "by the way");
        addMacroCase(vs, "macro.disabled", "b t w sp", F_NO_MACRO, "btw", "by the way");
        add(vs, "macro.undefined", "b t w sp");
    }

    // ---- long words (MAX_BUFF = 32) -------------------------------------
    {
        std::string many;
        for (int i = 0; i < 40; i++) many += (i ? " a" : "a");
        add(vs, "long.a40", many);
        add(vs, "long.nghieeng", "n g h i e e n g n g h i e e n g n g h i e e n g n g h i e e n g");
        add(vs, "long.a32s", "a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a s");
    }

    // ---- digits break / pass through ------------------------------------
    {
        add(vs, "digit.after", "a 1 s");
        add(vs, "digit.first", "1 a s");
        add(vs, "digit.break", "a s 1");
        add(vs, "digit.vni", "a 1 2", 1);
        add(vs, "number.word", "2 0 2 6");
    }

    // ---- control key ----------------------------------------------------
    {
        add(vs, "ctl.alone", "ctl:s");
        add(vs, "ctl.break", "a ctl:s");
        add(vs, "ctl.after", "a s ctl:a");
    }

    return vs;
}

// ---------------------------------------------------------------------------
// JSON output
// ---------------------------------------------------------------------------

static std::string jsonEscape(const std::string& s) {
    std::string out;
    for (size_t i = 0; i < s.size(); i++) {
        unsigned char c = (unsigned char)s[i];
        switch (c) {
            case '"':  out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\n': out += "\\n"; break;
            case '\t': out += "\\t"; break;
            case '\r': out += "\\r"; break;
            default:
                if (c < 0x20) {
                    char buf[8];
                    std::snprintf(buf, sizeof(buf), "\\u%04x", c);
                    out += buf;
                } else {
                    out.push_back((char)c);
                }
        }
    }
    return out;
}

// keys as authored: tokens separated by single spaces
static std::string normalizeKeys(const std::string& keys) {
    std::istringstream in(keys);
    std::string token, out;
    while (in >> token) {
        if (!out.empty()) out.push_back(' ');
        out += token;
    }
    return out;
}

static std::string caseLine(const Vec& v, const Result& r) {
    const CaseConfig& c = v.cfg;
    std::ostringstream o;
    o << "  {\"id\":\"" << jsonEscape(v.id) << "\""
      << ", \"keys\":\"" << jsonEscape(normalizeKeys(v.keys)) << "\""
      << ", \"input_type\":\"" << inputTypeName(c.inputType) << "\""
      << ", \"code_table\":\"" << codeTableName(c.codeTable) << "\""
      << ", \"spell_checking\":" << c.checkSpelling
      << ", \"modern_orthography\":" << c.modernOrthography
      << ", \"quick_telex\":" << c.quickTelex
      << ", \"restore_if_wrong_spelling\":" << c.restoreIfWrongSpelling
      << ", \"allow_consonant_zfwj\":" << c.allowConsonantZFWJ
      << ", \"quick_start_consonant\":" << c.quickStartConsonant
      << ", \"quick_end_consonant\":" << c.quickEndConsonant
      << ", \"free_mark\":" << c.freeMark
      << ", \"upper_case_first_char\":" << c.upperCaseFirstChar
      << ", \"use_macro\":" << c.useMacro
      << ", \"auto_caps_macro\":" << c.autoCapsMacro
      << ", \"caps_lock\":" << c.capsLock
      << ", \"macro\":";
    if (c.macroKey.empty())
        o << "null";
    else
        o << "{\"key\":\"" << jsonEscape(c.macroKey) << "\", \"value\":\""
          << jsonEscape(c.macroValue) << "\"}";
    o << ", \"out_hex\":\"" << jsonEscape(r.outHex) << "\""
      << ", \"out_text\":\"" << jsonEscape(r.outText) << "\""
      << ", \"cells\":" << r.cells
      << "}";
    return o.str();
}

static const char* kHeader =
    "{\n"
    "  \"format\": \"viekeys-engine-golden/1\",\n"
    "  \"description\": \"Golden vectors for the OpenKey C++ input engine (Sources/OpenKey/engine), captured through vKeyHandleEvent and applied the way the macOS host applies vKeyHookState. out_hex is canonical (the bytes the host types, in order); out_text is a display rendering only - for the 1-byte code tables (tcvn3, vni_windows, cp1258) every byte is shown as U+00XX, for unicode/unicode_compound it is the UTF-8 text. Regenerate with: bash docs/viekey/harness/run.sh --regen\",\n"
    "  \"entry_point\": \"vKeyHandleEvent(vKeyEvent::Keyboard, vKeyEventState::KeyDown, keycode, capsStatus, otherControlKey)\",\n"
    "  \"engine_sources\": [\"Sources/OpenKey/engine/Engine.cpp\", \"Sources/OpenKey/engine/Vietnamese.cpp\", \"Sources/OpenKey/engine/ConvertTool.cpp\", \"Sources/OpenKey/engine/Macro.cpp\", \"Sources/OpenKey/engine/SmartSwitchKey.cpp\"],\n"
    "  \"keys_grammar\": \"space separated tokens: a printable character (upper case = Shift), sp, bs, ret, enter, tab, esc, lt, rt, up, dn, ^x (caps lock), ctl:x (other control key held)\",\n";

static std::string buildJson(const std::vector<Vec>& vs, const std::vector<Result>& rs) {
    std::ostringstream o;
    o << kHeader;
    o << "  \"case_count\": " << vs.size() << ",\n";
    o << "  \"cases\": [\n";
    for (size_t i = 0; i < vs.size(); i++) {
        o << caseLine(vs[i], rs[i]);
        o << (i + 1 == vs.size() ? "\n" : ",\n");
    }
    o << "  ]\n}\n";
    return o.str();
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

static bool readFile(const std::string& path, std::string& out) {
    std::ifstream in(path.c_str(), std::ios::binary);
    if (!in) return false;
    std::ostringstream ss;
    ss << in.rdbuf();
    out = ss.str();
    return true;
}

// a serialized vector line: emitted as `  {"id":"...", ...`
static bool isCaseLine(const std::string& line) {
    return line.compare(0, 8, "  {\"id\":") == 0;
}

static void die(const std::string& msg) {
    std::fprintf(stderr, "harness: %s\n", msg.c_str());
    std::exit(2);
}

int main(int argc, char** argv) {
    std::string mode = "verify";
    std::string golden = "docs/viekey/harness/golden.json";
    std::string outPath;
    std::string only;

    for (int i = 1; i < argc; i++) {
        std::string a = argv[i];
        if (a == "--regen") mode = "regen";
        else if (a == "--verify") mode = "verify";
        else if (a == "--print") mode = "print";
        else if (a == "--trace") { mode = "trace"; gTrace = true; }
        else if (a == "--golden" && i + 1 < argc) golden = argv[++i];
        else if (a == "--out" && i + 1 < argc) outPath = argv[++i];
        else if (a == "--only" && i + 1 < argc) only = argv[++i];
        else {
            std::fprintf(stderr, "harness: unknown argument '%s'\n", a.c_str());
            return 2;
        }
    }

    std::vector<Vec> all = buildVectors();

    // duplicate ids are a harness bug: they would silently hide a vector
    {
        std::set<std::string> ids;
        for (size_t i = 0; i < all.size(); i++) {
            if (!ids.insert(all[i].id).second)
                die("duplicate vector id: " + all[i].id);
        }
    }

    std::vector<Vec> vs;
    for (size_t i = 0; i < all.size(); i++)
        if (only.empty() || all[i].id.find(only) != std::string::npos)
            vs.push_back(all[i]);
    if (vs.empty())
        die("no vector matched --only " + only);

    std::vector<Result> rs;
    rs.reserve(vs.size());
    for (size_t i = 0; i < vs.size(); i++)
        rs.push_back(runCase(vs[i]));

    std::string json = buildJson(vs, rs);

    if (mode == "print") {
        std::fwrite(json.data(), 1, json.size(), stdout);
        return 0;
    }

    if (mode == "trace") {
        std::fprintf(stderr, "traced %zu case(s)\n", vs.size());
        return 0;
    }

    if (mode == "regen") {
        if (!only.empty())
            die("refusing to regenerate from a filtered set (--only); drop it");
        std::string path = outPath.empty() ? golden : outPath;
        std::ofstream out(path.c_str(), std::ios::binary | std::ios::trunc);
        if (!out) die("cannot write " + path);
        out << json;
        out.close();
        std::printf("wrote %s (%zu cases)\n", path.c_str(), vs.size());
        return 0;
    }

    // verify: rebuild everything and compare against the committed golden file
    std::string expected;
    if (!readFile(golden, expected)) {
        std::fprintf(stderr, "harness: cannot read golden file '%s' (run run.sh --regen)\n",
                     golden.c_str());
        return 2;
    }
    if (expected == json) {
        std::printf("OK   %zu golden vectors reproduced by the live engine\n", vs.size());
        return 0;
    }

    // first differing line wins: the file is one case per line
    std::vector<std::string> a, b;
    {
        std::istringstream ia(expected), ib(json);
        std::string line;
        while (std::getline(ia, line)) a.push_back(line);
        while (std::getline(ib, line)) b.push_back(line);
    }
    size_t i = 0;
    while (i < a.size() && i < b.size() && a[i] == b[i]) i++;
    std::fprintf(stderr, "FAIL golden mismatch at line %zu\n", i + 1);
    std::fprintf(stderr, "  expected: %s\n", i < a.size() ? a[i].c_str() : "<missing line>");
    std::fprintf(stderr, "  got     : %s\n", i < b.size() ? b[i].c_str() : "<missing line>");

    // count differing *case* lines only: the header lines are not vectors, so
    // a header difference must not inflate the count past the case count
    size_t bad = 0;
    for (size_t k = 0; k < a.size() || k < b.size(); k++) {
        const std::string& la = k < a.size() ? a[k] : std::string();
        const std::string& lb = k < b.size() ? b[k] : std::string();
        if (la != lb && (isCaseLine(la) || isCaseLine(lb))) bad++;
    }
    if (bad == 0)
        std::fprintf(stderr, "header/metadata differs, but all %zu case lines match\n",
                     vs.size());
    else
        std::fprintf(stderr, "%zu of %zu case lines differ\n", bad, vs.size());
    return 1;
}
