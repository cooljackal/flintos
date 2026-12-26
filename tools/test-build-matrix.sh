#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Exercise the actual make recipes without needing cross toolchains or a board.
set -euo pipefail
cd "$(dirname "$0")/.."
plan() { make --no-print-directory -n "$@"; }
require() {
    [[ "$1" == *"$2"* ]] || { echo "Missing from build plan: $2" >&2; exit 1; }
}

all=$(plan check-all BOARD=)
for board in board-esp32s2 board-esp32-devkitc board-raspberry-pi-pico; do
    if [[ "$(plan check-all BOARD="$board")" != "$all" ]]; then
        echo "BOARD=$board changed the cross-target checks" >&2
        exit 1
    fi
done
require "$all" 'check --target xtensa-esp32-none-elf'
require "$all" 'check --target xtensa-esp32s2-none-elf'
require "$all" 'check --target thumbv6m-none-eabi'

s2=$(plan check-features BOARD=board-esp32s2)
require "$s2" 'clippy --target xtensa-esp32s2-none-elf'
require "$s2" '-p s2-selftest'
require "$s2" 'usb-test'
require "$s2" '-p radio-esp32'
require "$s2" 'kernel/board-esp32s2,kernel/debug-level-1,https'
for feature in rmt-test ulp-test ulp-riscv-test; do
    require "$s2" "$feature"
done
[[ "$s2" != *radio-bt* && "$s2" != *radio-ble* && "$s2" != *',self-test'* ]]
tls=$(plan flash BOARD=board-esp32s2 APP=wificonnect EXTRA_FEATURES=https)
require "$tls" '--release'
require "$tls" 'espflash flash target/xtensa-esp32s2-none-elf/release/wificonnect'
http=$(plan flash BOARD=board-esp32s2 APP=wificonnect EXTRA_FEATURES=blobs)
require "$http" 'espflash flash target/xtensa-esp32s2-none-elf/debug/wificonnect'
[[ "$http" != *--release* ]]
for board in board-esp32s2 board-m5-core2; do
    soak=$(plan build BOARD="$board" APP=wificonnect EXTRA_FEATURES=soak)
    require "$soak" '--release'
    require "$soak" '/release/wificonnect'
    candidate=$(plan build BOARD="$board" APP=wificonnect EXTRA_FEATURES=xarxa,https)
    require "$candidate" '--release'
    require "$candidate" '/release/wificonnect'
    require "$candidate" 'xarxa,https'
done
legacy=$(plan build BOARD=board-esp32s2 APP=demo EXTRA_FEATURES=self-test)
require "$legacy" '-p s2-selftest'
require "$legacy" 'xtensa-esp32s2-none-elf/debug/s2-selftest'
[[ "$legacy" != *',self-test'* ]]
classic=$(plan build BOARD=board-esp32-devkitc APP=demo EXTRA_FEATURES=self-test)
require "$classic" '-p demo'
require "$classic" ',self-test'
echo 'PASS cross-target checks and independent LX6/LX7 self-test selection'
