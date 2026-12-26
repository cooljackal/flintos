#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Check the real target dependency graph, including the test-only feature.
set -euo pipefail
toolchain=$1
reject() {
    local target=$1 board=$2 feature=$3 chip=$4 output errors
    if output=$(cargo "+$toolchain" check --color never --target "$target" \
        -Z build-std=core,compiler_builtins -p kernel --no-default-features \
        --features "$board,debug-level-1,$feature" 2>&1); then
        echo "ERROR: $board accepted $feature without an isolation backend" >&2
        exit 1
    fi
    # Ignore Cargo's summary, but never count a toolchain failure or missing
    # architecture symbol as evidence that the feature was rejected correctly.
    errors=$(printf '%s\n' "$output" | grep '^error' | grep -v '^error: could not compile' || true)
    if [[ "$errors" != "error: task-isolation unavailable on $chip: "* || "$errors" == *$'\n'* ]]; then
        printf '%s\n' "$output" >&2
        exit 1
    fi
    echo "PASS $board rejected $feature"
}

for feature in task-isolation isolation-test; do
    reject "$2" board-m5-core2 "$feature" ESP32
    reject "$3" board-esp32s2 "$feature" ESP32-S2
done
