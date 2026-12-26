# SPDX-License-Identifier: Apache-2.0
"""Check a wificonnect soak capture without echoing network identifiers."""

import argparse
import re
from pathlib import Path


def check(lines, minutes):
    if minutes < 1:
        raise ValueError("use at least one full minute")
    count = 0
    first = previous = 0
    saw_heap = saw_health = False
    heap = []
    for line in lines:
        if any(marker in line for marker in (
            "[retry]", "[wifi] DISCONNECTED", "PANIC", "stack overflow",
            "[health] disconnect_code=", "ERROR ",
        )):
            raise ValueError("session interrupted")
        match = re.search(r"\[health\] online rx_drop=(\d+) tx_fail=(\d+) events_lost=(\d+)", line)
        if match:
            saw_health = True
            drops = tuple(map(int, match.groups()))
            if any(drops):
                raise ValueError("lost frame or event")
        match = re.search(r"\[bench\] free=(\d+) largest=(\d+)", line)
        if match:
            saw_heap = True
            heap.append(tuple(map(int, match.groups())))
        if "[bench] exchange=" not in line:
            continue
        match = re.search(
            r"\[\s*(\d+)\].*\[bench\] exchange=(\d+) tls=(true|false) status=200 elapsed_ms=(\d+)", line
        )
        if not match:
            raise ValueError("missing timestamp or failed exchange")
        end, number, tls, elapsed = match.groups()
        if count and not (saw_heap and saw_health):
            raise ValueError("missing intermediate health reports")
        saw_heap = saw_health = False
        count += 1
        if int(number) != count or (tls == "true") != (count % 2 == 1):
            raise ValueError("unexpected sequence or protocol")
        start = int(end) - int(elapsed)
        if start < 0 or int(elapsed) > 45000:
            raise ValueError("exchange exceeded deadline")
        if count == 1:
            first = start
        elif not 60000 <= start - previous <= 65000:
            raise ValueError("missing minute or clock reset")
        previous = start
    if count < minutes + 1 or previous - first < minutes * 60000:
        raise ValueError("incomplete soak")
    if not (saw_heap and saw_health):
        raise ValueError("missing health reports")
    return (f"{count} successful exchanges in {previous - first} ms between starts, "
            f"free heap {heap[0][0]} -> {heap[-1][0]}, "
            f"smallest reported largest block {min(block for _, block in heap)}")


def self_test():
    report = "[health] online rx_drop=0 tx_fail=0 events_lost=0"
    sample = "[bench] free=8000 largest=4000"
    first = "[ 1200][task] INFO [bench] exchange=1 tls=true status=200 elapsed_ms=1000"
    last = "[60600][task] INFO [bench] exchange=2 tls=false status=200 elapsed_ms=400"
    good = [first, sample, report, last, sample, report]
    check(good, 1)
    for bad in (
        good[:-1], good[:2] + good[3:], good[:4] + [report],
        good[:3], good + [first], good + ["[retry]"], good + ["PANIC"],
        good + [report.replace("rx_drop=0", "rx_drop=1")],
        good + [report.replace("events_lost=0", "events_lost=1")],
        [first, last], [first, sample, report, last.replace("false", "true"), sample],
        [first, sample, report, last.replace("60600", "70600"), sample],
        [first, sample, report, last.replace("status=200", "status=500"), sample],
    ):
        try:
            check(bad, 1)
        except ValueError:
            continue
        raise AssertionError("accepted a broken soak capture")
    print("PASS Wi-Fi soak capture fixtures")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--minutes", type=int, default=15)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--log", type=Path)
    mode.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
    else:
        try:
            with args.log.open(encoding="utf-8", errors="replace") as log:
                print("PASS", check(log, args.minutes))
        except ValueError as error:
            raise SystemExit(f"FAIL {error}") from error
