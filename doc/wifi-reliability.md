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
