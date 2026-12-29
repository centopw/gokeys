//
//  shim.cpp - VieKeys harness: the app-layer globals the engine needs.
//
//  Sources/OpenKey/engine/*.cpp declare these as `extern int` in Engine.h and
//  never define them: the macOS/Windows/Linux app layer owns them (see
//  Sources/OpenKey/macOS/ModernKey/AppDelegate.m for the shipping defaults).
//  The engine core only *reads* the ones defined here; nothing else in the
//  engine references a factor beyond this list.
//
//  IMPORTANT (verified by linking Engine.cpp + Vietnamese.cpp + ConvertTool.cpp
//  + Macro.cpp + SmartSwitchKey.cpp): the engine references exactly these 13
//  globals. It is NOT just the 3 the swarm brief named - that brief listed the
//  symbols left over from a build that also linked Eng.cpp, which does not
//  exist in this fork.
//
//  Engine.h declares 22 `extern int` config globals. 13 are read by the engine
//  (the ones defined below), and these 9 are declared but never read by any
//  engine .cpp - so they are not modelled here and a Rust port does not need
//  them in its core:
//     vLanguage, vSwitchKeyStatus, vFixRecommendBrowser, vUseMacroInEnglishMode,
//     vUseSmartSwitchKey, vTempOffSpelling, vTempOffOpenKey, vRememberCode,
//     vOtherLanguage.
//
//  Four more names appear in the app layer but are NOT engine symbols at all -
//  they are not declared in Engine.h and occur nowhere in Sources/OpenKey/engine
//  (verified with grep over engine/, including platforms/{mac,win32,linux}.h).
//  They belong to the macOS/Windows host only and must not be read as part of
//  the engine's config surface:
//     vSendKeyStepByStep, vShowIconOnDock, vPerformLayoutCompat,
//     vFixChromiumBrowser.
//
//  Defaults below mirror the static initialisers in AppDelegate.m so a driver
//  that does not override anything reproduces the shipping macOS
//  configuration. One exception worth knowing: AppDelegate.m:33 says
//  vUseModernOrthography = 1, but loadDefaultConfig (:296) writes 0 (old
//  orthography) on first launch / "reset to default". The shim keeps the
//  static initialiser, i.e. modern; every vector states the flag it uses, and
//  docs/viekey/harness/golden.json pairs both via ortho.modern.* / ortho.old.*.
//

#include "Engine.h"

// input method / spelling: the knobs the engine actually reads
int vInputType = 0;                 // 0 Telex, 1 VNI, 2 SimpleTelex1, 3 SimpleTelex2
int vCodeTable = 0;                 // 0 Unicode, 1 TCVN3, 2 VNI Windows, 3 Unicode Compound, 4 CP1258
int vFreeMark = 0;                  // 1: allow a mark key after the end consonant
int vCheckSpelling = 1;             // 1: only transform spellable words
int vUseModernOrthography = 1;      // 1: oà/uý placement, 0: òa/úy
int vQuickTelex = 0;                // 1: cc->ch, gg->gi, kk->kh, nn->ng, qq->qu, pp->ph, tt->th, uu->ươ
int vRestoreIfWrongSpelling = 0;    // 1: undo the whole word when it turns out unspellable
int vAllowConsonantZFWJ = 0;        // 1: z/f/w/j count as consonants for spelling
int vQuickStartConsonant = 0;       // 1: f->ph, j->gi, w->qu at word start
int vQuickEndConsonant = 0;         // 1: g->ng, h->nh, k->ch at word end
int vUseMacro = 1;                  // 1: macro expansion on a word-break key
int vUpperCaseFirstChar = 0;        // 1: auto-capitalise the first letter after . / return
int vAutoCapsMacro = 0;             // 1: Btw/BTW macro matching capitalises the expansion
