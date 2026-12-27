---
title: M5StickC (original)
description: Test the original M5StickC display, buttons, microphone, real-time clock, deep sleep and Wi-Fi with FlintOS.
---

<!-- SPDX-License-Identifier: Apache-2.0 -->

Use `BOARD=board-m5-stickc` for the original ESP32-PICO-D4 with the
80 × 160 ST7735S display. StickC Plus models use different panels.
Check the [M5Stack pin map](https://docs.m5stack.com/en/core/StickC)
before connecting external hardware.

## First hardware check

Follow the [ESP32 setup guide](/users/quickstart/), then replace `COM5`
with your serial port. Each flash command replaces the running app.
Close the serial monitor before flashing again.

```sh
make flash BOARD=board-m5-stickc APP=stickprobe PORT=COM5
```

Look for red, green, blue and yellow bars inside a white border. The red
LED blinks three times. Press and release front A and side B separately.
Each button should light the LED while held and log both transitions at
115200 baud.

## Onboard tests

Replace `stickprobe` in the command above with the app you want to run.

| App | Hardware | What to check |
|---|---|---|
| `imu` | MPU6886 | Acceleration, angular rate and temperature. Older SH200Q units need a different driver. |
| `battery` | AXP192 | Battery voltage and charging current. |
| `rtc` | BM8563 | Calendar time advances across resets with USB connected. The app only reads the clock. A low-voltage warning means the calendar needs setting. |
| `ulpprobe` | Low-power coprocessor | Look for `ULP wake=true counter=3` after deep sleep. All three trials woke before the five-second backup timer. |

## Microphone and infrared

**Disconnect HAT wiring before the microphone test.** GPIO0 drives the
microphone clock and also reaches the header. GPIO34 carries the audio data.

```sh
make flash BOARD=board-m5-stickc APP=stickprobe PORT=COM5 EXTRA_FEATURES=mic-test,ir-test
```

- **Front A** starts another microphone measurement. Clap within 1.5 seconds
  and compare the peak levels with a quiet run. Only levels are logged.
- **Side B** sends 38 kHz infrared bursts. A counter measured 152–153 edges per
  4 ms on a copy of the waveform routed to the red LED. Optical output from
  the GPIO9 emitter still needs verification with an IR receiver.

## Wi-Fi and reconnects

Set `FLINT_WIFI_SSID` and `FLINT_WIFI_PASS` in the environment or the
git-ignored `.env` in the repository root. Use a WPA2 network with internet
access. **Keep the firmware private.** It contains the credentials. The
probe keeps network settings in RAM and can reuse radio calibration from
flash. It does not remove settings saved by older firmware.

```sh
make blobs
make flash BOARD=board-m5-stickc APP=wificonnect PORT=COM5 EXTRA_FEATURES=https,recovery-test
```

The probe uses smoltcp, obtains a DHCP lease, resolves `example.com` and
checks an HTTPS response using a pinned public key. It then disconnects
once and repeats the test. Expect two HTTP 200 responses. Use
`EXTRA_FEATURES=blobs` for plain HTTP.

| Measurement | Original StickC result |
|---|---|
| Reconnect | Both forced disconnects recovered. Reusing the network settings cut configuration from 1,306 ms to 4 ms. Association still took about 2.1 seconds. |
| Stack use | The Wi-Fi task used 2,956 of 4,608 bytes at peak (64.1%). |
| Calibration | After a verified backup and an authorized reset of the settings partition, the first boot saved calibration and the next boot loaded it. |

Earlier intermittent join failures did not recur in the final trials.
Their cause remains unknown. See the [hardware test record](https://github.com/cooljackal/flintos/blob/main/doc/stickc.md)
and [Wi-Fi stack comparison](https://github.com/cooljackal/flintos/blob/main/doc/wifi-reliability.md#stack-comparison).
