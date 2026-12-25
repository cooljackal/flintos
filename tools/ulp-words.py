# SPDX-License-Identifier: Apache-2.0
"""Print classic ESP32 ULP FSM words for a self-contained .text program.

Place Espressif's esp32ulp-elf tools on PATH. Link at RTC word zero.
FlintOS stores the resulting Rust constants so ordinary builds need no assembler.
"""
import argparse
from pathlib import Path
import struct
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        obj = Path(directory) / "ulp.o"
        elf = obj.with_suffix(".elf")
        raw = obj.with_suffix(".bin")
        subprocess.run(["esp32ulp-elf-as", "-o", obj, args.source], check=True)
        subprocess.run(["esp32ulp-elf-ld", "-e", "0", "-Ttext=0", "-o", elf, obj], check=True)
        subprocess.run(["esp32ulp-elf-objcopy", "-O", "binary", "-j", ".text", elf, raw], check=True)
        code = raw.read_bytes()
        if not code or len(code) > 8192 or len(code) % 4:
            parser.error("expected 1 to 2048 complete instruction words")
        print(", ".join(f"0x{word:08x}" for word, in struct.iter_unpack("<I", code)))


if __name__ == "__main__":
    main()
