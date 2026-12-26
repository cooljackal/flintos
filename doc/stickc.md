<!-- SPDX-License-Identifier: Apache-2.0 -->

# Original M5StickC

Use `board-m5-stickc` for the original ESP32-PICO-D4 with the 80 by 160
ST7735S display. Plus models have different panels. See the
[manufacturer pin map](https://docs.m5stack.com/en/core/StickC).
These tests only need USB.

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
| `rtc` | BM8563 at 0x51 | Low voltage flagged. Raw seconds advanced in `stickprobe`, but the calendar needs setting. |
| `stickprobe` | GPIO10, GPIO37 and GPIO39 | LED pad readback passed three cycles. Buttons use active-low inputs. |
| `stickprobe` | ST7735S | SPI writes completed. Only this probe enables the panel and backlight rails. |

The internal I2C devices share GPIO21/22. Grove and HAT pads are excluded
from loopback tests. The IR transmitter and PDM microphone remain untested.
