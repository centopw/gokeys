# Sourced by the page checks. `webkit_run WORK ROOT JOBS REPORT_ID VIEWS [SHOTS]`
# renders the jobs with checks/webkit.swift and leaves WORK/reports/NAME.json.
webkit_run() {
  local work=$1 here swift=/usr/bin/swiftc
  here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
  mkdir -p "$work/reports"
  if [ ! -x "$work/webkit" ]; then
    # The Command Line Tools compiler, not Xcode's: an Xcode whose SDK predates
    # the running macOS cannot load the standard library for it.
    [ -x "$swift" ] || swift=$(xcrun --find swiftc 2>/dev/null) || {
      echo "no swiftc: install the Xcode command line tools" >&2
      return 2
    }
    "$swift" -O "$here/webkit.swift" -o "$work/webkit" 2>"$work/swift.log" || {
      cat "$work/swift.log" >&2
      return 2
    }
  fi
  "$work/webkit" "$2" "$3" "$work/reports" "$4" "$5" ${6:+"$6"}
}
