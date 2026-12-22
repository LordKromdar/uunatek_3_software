#!/bin/bash
# Structural test: verifies the repo layout matches the target organization.
# Expected: Rust code at repo root, Python code in python/ subdir.

set -e
cd "$(dirname "$0")"

fail=0

check() {
  if [ "$2" = "exists" ]; then
    if [ ! -e "$1" ]; then echo "FAIL: $1 should exist"; fail=1; else echo "PASS: $1 exists"; fi
  elif [ "$2" = "absent" ]; then
    if [ -e "$1" ]; then echo "FAIL: $1 should not exist"; fail=1; else echo "PASS: $1 absent"; fi
  fi
}

# Python files should be in python/ subdir
check "python/main.py" exists
check "python/grbl_streamer.py" exists
check "python/svg_loader.py" exists
check "python/gcode_gen.py" exists
check "python/requirements.txt" exists

# Python files should NOT be at top level
check "main.py" absent
check "grbl_streamer.py" absent
check "svg_loader.py" absent
check "gcode_gen.py" absent
check "requirements.txt" absent

# Rust code should be at repo root
check "Cargo.toml" exists
check "Cargo.lock" exists
check "crates" exists
check "crates/cli/src/main.rs" exists

# Old subdirs should be gone
check "plotte.rs" absent
check "plotter-rs" absent

if [ "$fail" -eq 0 ]; then
  echo ""
  echo "All structural checks passed."
else
  echo ""
  echo "Some structural checks FAILED."
fi
exit $fail
