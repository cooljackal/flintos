<!-- SPDX-License-Identifier: Apache-2.0 -->

# Wi-Fi station reliability

The Core2 and ESP32-S2-WROVER use the same station test. It connects
directly to the configured WPA2 network. Use `wifiscan` separately for a
survey. The app reports configuration time (including passphrase processing),
time waiting for the link, disconnect codes and application results. The
driver still scans when needed. A requested disconnect has reason 8.

Run `make blobs` and supply `FLINT_WIFI_SSID` and `FLINT_WIFI_PASS` through
the environment or the ignored local `.env`. Keep firmware images private.
The test sends requests to `example.com`. HTTPS uses the
[pinned key](plan-radio.md#phase-6--network-stack). Each row below is a
separate image.

```sh
make flash APP=wificonnect BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=soak
make flash APP=wificonnect BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=soak
```

| Feature | What to look for |
|---|---|
| `blobs` | HTTP 200 followed by periodic health reports |
| `https` | Authenticated TLS 1.3 and HTTP 200 |
| `recovery-test` | One local disconnect after HTTP success, an automatic join, another HTTP 200 and a renewed lease |
| `loss-test` | 64 deliberate queue overflows, one locally suppressed outbound DHCP request, a lease and HTTP 200 |
| `soak` | Release firmware, alternating HTTPS and HTTP each minute on the same link, beginning with HTTPS |

During recovery the DHCP client caps its local lease at 40 seconds. The
access point and DHCP server are unchanged. Normal firmware uses the
server's lease. The client keeps polling between requests and refreshes
the gateway every 30 seconds. On a failed session it waits 500 ms, doubling
up to 30 seconds. After a successful exchange the delay starts over.
A network error while still associated restarts the IP session. A lost
link requires a new association.

Capture the 115200-baud UART from boot through at least the sixteenth
exchange and its health report. Check one log per device with
`python tools/wifi-soak.py --log capture.txt --minutes 15`. This requires
ordered, alternating HTTP 200 results over at least 15 minutes of board time.
A restart, retry, incomplete exchange sequence or reported queue, transmit
or event loss fails the check. Free heap is sampled after exchanges and
at refreshes. It does not measure peak allocation during TLS.

## Measurements

| Check | Core2 | S2-WROVER |
|---|---|---|
| Baseline with survey, boot to association | 4.22–4.38 s | 7.11–7.23 s |
| Direct connection, boot to association | 2.09–2.15 s | 4.87–5.02 s |
| Disconnect event to next HTTP 200 | 3.24 s | 5.32 s |
| DHCP renewal reports after reconnect | 2 | 2 |
| Deliberate loss and queue pressure | 2/2 runs passed | 2/2 runs passed |

Four debug boots per board and configuration reached HTTP 200. The
previous intermittent join timeout did not recur in this sample. Skipping
the survey reduced the measured startup delay. These results do not
identify the cause of the earlier timeout. The loss test exercises the
actual receive ring with synthetic frames before the first callback is
registered. The deliberately suppressed request exercises the stack's
retransmission on a real network. No external interference was generated.

A software disconnect does not reproduce all router outages or loss of
radio coverage. Group-key rotation still needs a controlled access point.

Both boards completed all 16 alternating requests in each of two 15-minute
runs without reconnecting. In the first run the Core2 dropped zero frames
and the S2 dropped 30. The probe now excludes non-IPv4 traffic except ARP
and multicast groups it never joins before enqueueing. With that filter,
both captures passed the checker with zero queue drops, transmit errors
or lost events. The smallest sampled largest free blocks were 113,840 bytes
(Core2) and 84,752 bytes (S2). The captures did not identify the dropped
frames. These runs do not prove what caused the difference.

## Experimental Xarxa backend

Set `EXTRA_FEATURES=xarxa` for HTTP or `EXTRA_FEATURES=xarxa,https` for
the pinned HTTPS probe. Both select a release build. The `wificonnect`
app selects the backend at compile time. The station, Ethernet frame queue,
TLS verifier, credentials and retry policy are shared. The optional
[Xarxa](https://github.com/embassy-rs/xarxa) 0.15.0 backend uses one
interface, one TCP socket and one DNS socket. Its four-packet pool is
allocated once from internal memory and retained across reconnects.
The experimental app uses a 32 KiB task stack even for plain HTTP.
The default backend remains smoltcp.

## Stack comparison

**Keep smoltcp as the default.** Xarxa saved about 9 KiB of linked flash
but left about 6 KiB less free heap on each board. Its timing advantage
on the Core2 reversed on the S2. Both stacks recovered from a real link
interruption on the Core2. These samples give no consistent speed or
reliability advantage that would justify changing the default.

Five resets per row, same network, release profile, 32 KiB task stack,
and pinned HTTPS request. Every reset eventually returned HTTP 200.
Times are in milliseconds. The boot column includes association and retries.
The exchange column covers DHCP, DNS, TCP and TLS through the status line
on the successful attempt. Free heap is the median after the first response.
Flash is the build report total before image padding.

| Board | Stack | Boot median (range) | Exchange median (range) | Free bytes | Flash KiB |
|---|---|---:|---:|---:|---:|
| Core2 | smoltcp | 12,384 (4,938–26,523) | 10,358 (1,823–24,536) | 118,400 | 516.4 |
| Core2 | Xarxa | 5,198 (3,784–15,077) | 1,870 (1,275–4,583) | 112,424 | 507.3 |
| S2-WROVER | smoltcp | 9,803 (9,665–19,840) | 5,382 (5,256–15,374) | 85,856 | 467.6 |
| S2-WROVER | Xarxa | 20,099 (10,164–21,045) | 15,701 (5,719–16,612) | 79,680 | 458.4 |

One Core2 boot per stack retried automatically. Neither S2 series retried.
Nineteen complete initial health reports showed zero losses. One S2 Xarxa
capture ended during the health report after the status and heap readings.
Some DHCP acquisitions took 10–20 seconds. The runs were sequential on a
live network, so the measurements include network variation and cannot
isolate stack processing time.

All four board and stack combinations also passed the 15-minute soak
with 16 HTTP 200 responses each, alternating HTTPS and HTTP. No retries,
queue drops, transmit failures or lost events were reported. The smallest
sampled largest free blocks for Xarxa were 107,664 bytes on Core2 and
78,576 bytes on S2-WROVER. These tests did not exercise access point
power cycling or a controlled group-key rotation.

To reproduce, flash `wificonnect` with `EXTRA_FEATURES=soak` and then
`EXTRA_FEATURES=xarxa,soak`. Save a separate UART log from each reset
through the first online health report. Run
`python tools/wifi-soak.py --boots boot1.log boot2.log boot3.log boot4.log boot5.log`
once per board and stack. The tool counts retries and reports the number
of complete zero-loss health reports separately from HTTPS success.

## DHCP timing experiment

Both station backends and the DHCP-only helper now wait until at least
25 ms after the connected event before the first DHCP poll. This includes
setup time. Receive registration precedes the wait, and reconnecting starts
a fresh interval. Renewals and later requests do not incur another delay.

To trace the default behavior, build the release `wificonnect` image with
`EXTRA_FEATURES=soak,dhcp-trace`. Append `,xarxa` to select Xarxa.
Tracing is off by default. The original timing comparison below used
commit `c251213` with `dhcp-trace` for the baseline and `dhcp-delay` for
the minimum.

The probe keeps up to 16 DHCP packet events in RAM and prints them after
the lease or probe error. The `[dh]` summary gives callback registration,
first poll and completion in microseconds since association. Packet times
mark submission to the Wi-Fi driver or arrival at the receive callback.
Types 1, 2, 3 and 5 mean DISCOVER, OFFER, REQUEST and ACK. For received
packets, `match` compares the transaction ID to the most recent submission.
On transmit, zero `rc` means the driver accepted the frame. Neither timestamp
establishes delivery over the air. An event count above 16 indicates truncation.

Each board ran 20 resets per condition at 75-second intervals with balanced
order. Times include the wait and exclude association, DNS and HTTPS.
All 160 resets reached HTTPS 200. One Core2 smoltcp reset with the minimum
needed three association retries before the DHCP measurement began.

| Board | Stack | Median lease, normal / 25 ms minimum | Under one second, normal / minimum |
|---|---|---:|---:|
| Core2 | smoltcp | 96.9 / 94.3 ms | 19 / 20 |
| Core2 | Xarxa | 10,063.9 / 92.4 ms | 8 / 20 |
| S2-WROVER | smoltcp | 95.3 / 90.8 ms | 14 / 20 |
| S2-WROVER | Xarxa | 1,152.5 / 102.1 ms | 10 / 20 |

Without the minimum, 26 of 80 trials repeated DISCOVER before the first
observed OFFER. With the minimum, none repeated DISCOVER and the slowest
lease took 175.5 ms. The evidence supports testing a common station startup
delay. These results are from one network and do not identify where an
early packet was lost. The earlier hour-long tests did not include the delay.
