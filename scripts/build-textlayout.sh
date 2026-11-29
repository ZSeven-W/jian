#!/usr/bin/env bash
# Pure-Rust text shaping & layout helper (`jian-text` / `parley`).
# Retained as a compatibility wrapper after Skia removal — forwards
# directly to `cargo` without requiring any legacy Python or depot_tools
# workarounds.
set -euo pipefail
exec cargo "$@"
