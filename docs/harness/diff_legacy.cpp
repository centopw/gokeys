//
//  diff_legacy.cpp - the legacy side of docs/harness/diff.sh.
//
//  Reads one keystroke sequence per line on stdin and prints
//  `keys<TAB>text-the-field-ends-with`, the same interface as the Rust
//  `harness_dump --example`. The field starts with `XY`, so text the engine
//  deletes from before the word shows up as a missing prefix.
//
//  Every line runs in a fresh process: the legacy engine keeps its word state
//  in globals and only `vKeyInit` + a Mouse/MouseDown event resets all of it,
//  so a single process would leak state between lines and hide exactly the
//  differences this harness exists to find (see `fresh.cpp` in the fuzz corpus
//  that found the two bugs this catches).
//
//  Settings arrive as one `u32` bitmask, the numbering the Rust dump uses:
//
//      bit 0 spell checking OFF      bit 5 allow consonant zfwj
//      bit 1 modern orthography ON   bit 6 quick start consonant
//      bit 2 restore-if-wrong ON     bit 7 quick end consonant
//      bit 3 quick telex ON          bits 8-9 method (0 Telex .. 3 Simple 2)
//      bit 4 free mark ON
//
//  Usage: diff_legacy <mask> < lines
//
#include <cstdio>
#include <utility>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <string>
#include <sys/wait.h>
#include <unistd.h>
#include <vector>

#define main harness_main
#include "driver.cpp"
#undef main

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: diff_legacy <mask>\n");
        return 2;
    }
    int mask = std::atoi(argv[1]);
    auto bit = [&](int i) { return (mask >> i) & 1; };

    // The macro path is swept too: the table comes from DIF_MACROS (below), and
    // with it empty `findMacro` never matches, so nothing changes.
    vUseMacro = 1;
    vCheckSpelling = bit(0) ? 0 : 1;
    vUseModernOrthography = bit(1);
    vRestoreIfWrongSpelling = bit(2);
    vQuickTelex = bit(3);
    vFreeMark = bit(4);
    vAllowConsonantZFWJ = bit(5);
    vQuickStartConsonant = bit(6);
    vQuickEndConsonant = bit(7);
    vInputType = (mask >> 8) & 3;

    extern std::map<Uint32, Uint32> _characterMap;

    // An optional macro table for both sides: `DIF_MACROS="ko=không;btw=by the
    // way"`. The engine's macro table is global (`initMacroMap`), so it is set
    // once per child before the keys run.
    std::vector<std::pair<std::string, std::string>> macros;
    if (const char* env = std::getenv("DIF_MACROS")) {
        std::string all(env);
        size_t at = 0;
        while (at <= all.size()) {
            size_t end = all.find(';', at);
            std::string pair = all.substr(at, end == std::string::npos ? std::string::npos : end - at);
            size_t eq = pair.find('=');
            if (eq != std::string::npos)
                macros.emplace_back(pair.substr(0, eq), pair.substr(eq + 1));
            if (end == std::string::npos) break;
            at = end + 1;
        }
    }

    std::vector<std::string> lines;
    std::string line;
    while (std::getline(std::cin, line))
        lines.push_back(line);

    for (auto& keys : lines) {
        std::fflush(stdout);
        pid_t pid = fork();
        if (pid == 0) {
            vKeyInit();
            vKeyHandleEvent(vKeyEvent::Mouse, vKeyEventState::MouseDown, 0);
            vSetCheckSpelling();
            for (auto& m : macros) addMacro(m.first, m.second);

            std::vector<std::string> field = {"X", "Y"};
            for (char ch : keys) {
                bool backspace = ch == '<';
                bool enter = ch == '\r';
                bool tab = ch == '\t';
                Uint32 kc = ch == ' ' ? KEY_SPACE
                          : backspace ? KEY_DELETE
                          : enter ? KEY_RETURN
                          : tab ? KEY_TAB
                                : _characterMap[(Uint32)ch];
                vKeyHandleEvent(vKeyEvent::Keyboard, vKeyEventState::KeyDown,
                                (Uint16)(kc & 0xFFFF), (kc & CAPS_MASK) ? 1 : 0, false);
                int code = HookState.code;
                if (code == vDoNothing) {
                    if (backspace)
                        field.pop_back();
                    else if (enter)
                        field.push_back("\n");
                    else if (tab)
                        field.push_back("\t");
                    else
                        field.push_back(std::string(1, ch));
                } else if (code == vReplaceMaro) {
                    // The host deletes `backspaceCount` characters (the
                    // trigger's keys, which the engine has already dropped from
                    // `hMacroKey`) and types the expansion, then the break key
                    // it replayed.
                    for (int b = 0; b < HookState.backspaceCount && !field.empty(); b++)
                        field.pop_back();
                    for (size_t i = 0; i < HookState.macroData.size(); i++)
                        field.push_back(renderUnit(HookState.macroData[i]));
                    field.push_back(backspace ? std::string()
                                              : enter ? std::string("\n")
                                              : tab ? std::string("\t")
                                                    : std::string(1, ch));
                } else {
                    for (int b = 0; b < HookState.backspaceCount && !field.empty(); b++)
                        field.pop_back();
                    for (int c = HookState.newCharCount - 1; c >= 0; c--)
                        field.push_back(renderUnit(HookState.charData[c]));
                    if (code != vWillProcess)
                        field.push_back(backspace ? std::string()
                                                  : enter ? std::string("\n")
                                                  : tab ? std::string("\t")
                                                        : std::string(1, ch));
                    if (code == vRestoreAndStartNewSession)
                        startNewSession();
                }
            }
            std::string text;
            for (auto& piece : field)
                text += piece;
            std::printf("%s\t%s\n", keys.c_str(), text.c_str());
            std::fflush(stdout);
            _exit(0);
        }
        int status = 0;
        if (pid < 0 || waitpid(pid, &status, 0) < 0) {
            std::fprintf(stderr, "diff_legacy: fork failed\n");
            return 2;
        }
    }
    return 0;
}
