<!-- SPDX-License-Identifier: Apache-2.0 -->

# Original M5StickC

Use `board-m5-stickc` for the original ESP32-PICO-D4 with the 80 by 160
ST7735S display. Plus models have different panels. See the
[manufacturer pin map](https://docs.m5stack.com/en/core/StickC).
The onboard checks need only USB. The Wi-Fi tests also need a WPA2 network with internet access.

```sh
make flash BOARD=board-m5-stickc APP=stickprobe PORT=COM5
```

Replace COM5 with the board's port. The probe samples the seconds register
without changing the clock, draws four horizontal color bands inside a
one-pixel white border and blinks the red LED three times. Press and
release front A and side B separately. Each should light the LED while held
and print a distinct press and release at 115200 baud. A successful SPI
transfer alone cannot verify the picture.

| App | Hardware | Observation |
|---|---|---|
| `imu` | MPU6886 at 0x68 | Chip ID 0x19 and repeated acceleration, angular rate and temperature readings. Older SH200Q revisions need another driver. |
| `battery` | AXP192 at 0x34 | Battery voltage and charging current read successfully. One initial timeout, then nine successive samples after reset. |
| `rtc` | BM8563 at 0x51 | After setting UTC, the low-voltage flag cleared. The read-only example showed advancing calendar time across resets with USB connected. |
| `ulpprobe` | ESP32 ULP | Three deep-sleep runs woke from the ULP with retained counter 3. The five-second backup timer was not needed. |
| `stickprobe` | GPIO10, GPIO37 and GPIO39 | LED pad readback passed three cycles. Both active-low buttons reported distinct press and release events. |
| `stickprobe` | ST7735S | Red, green, blue and yellow bars confirmed on the original screen. Only this probe enables the panel and backlight rails. |

The internal I2C devices share GPIO21/22. Grove and HAT pads are excluded
from loopback tests.

## Wi-Fi

Use the local Wi-Fi settings described in the [README](../README.md).
The two builds use the default smoltcp stack and contact example.com.

```sh
make flash BOARD=board-m5-stickc APP=wificonnect EXTRA_FEATURES=blobs PORT=COM5
make flash BOARD=board-m5-stickc APP=wificonnect EXTRA_FEATURES=https PORT=COM5
```

For a forced disconnect after the first HTTPS response, use
`EXTRA_FEATURES=https,recovery-test`. Expect two leases and two HTTP 200
responses per boot. The second join reuses the accepted configuration
and performs a fresh handshake. The app keeps network settings in RAM.
The firmware image itself still contains the build credentials.

| Check | Original StickC observation |
|---|---|
| Calibration | Existing non-FlintOS data blocked writes. After a verified backup and authorized reset of the settings partition, the first boot saved calibration and the next boot loaded it. |
| Wi-Fi task | Peak use was 2,956 bytes. Increasing the stack from 3,584 to 4,608 bytes brought usage from 82.5% to 64.1%. |
| Recovery | Configuration took 1,306 ms on a forced rejoin before the fix and 4 ms on each of two final runs. Association itself still took about 2.1 seconds. |
| Network | HTTP and HTTPS returned 200. Both final HTTPS runs recovered after the requested disconnect. The earlier intermittent association failures did not recur during these runs. Their cause remains unknown. |

## Microphone

Disconnect any HAT wiring first. The microphone shares its clock on GPIO0
with the expansion header. Use the following build for the microphone test.

```sh
make flash BOARD=board-m5-stickc APP=stickprobe EXTRA_FEATURES=mic-test PORT=COM5
```

The probe powers the microphone via AXP192 GPIO0 at 2.8 V. I2S0 drives
a 1.024 MHz clock and converts PDM on GPIO34 to 16 kHz PCM. After one
warm-up block, the probe reports peak-to-peak counts for 32 finite blocks.
Only levels leave the device. Press front A to repeat and clap near the
microphone during the next 1.5 seconds. Counts are relative, not calibrated
sound pressure. The probe releases the clock and switches off the microphone
supply after each measurement.

## Infrared transmitter

```sh
make flash BOARD=board-m5-stickc APP=stickprobe EXTRA_FEATURES=ir-test PORT=COM5
```

Use `EXTRA_FEATURES=mic-test,ir-test` for both tests with the HAT disconnected.
The IR test runs once at startup and repeats on side B. It sends short
38 kHz bursts on GPIO9 with [active-low polarity](https://docs.m5stack.com/en/arduino/m5stickc/ir).
These bursts carry no remote-control command.

GPIO9 read high even when driven low on the test unit. For the first four
bursts the probe also routes the same waveform to the red LED on GPIO10.
The pulse counter measured 152–153 rising edges per 4 ms there and a quiet
high interval between bursts. The serial pass flag covers only this mirror.
The probe then turns off the red LED and sends 48 more bursts over about
two seconds. Check the emitter with an IR receiver or a camera sensitive
to infrared. A camera can show light but cannot verify carrier frequency.
