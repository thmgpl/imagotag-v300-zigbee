# Driving the screen from an ESP32

An earlier approach from December 2026, before the Zigbee firmware. The original processor is held in reset and an ESP32 drives the screen through the test pads. The factory firmware stays untouched.

> **Status:** worked on a breadboard. It drew a test image and demo screens in a loop, on a label sold as black and white (`V300 5.9 F BW`, screen ID `71 38 5A`). The four-colour screen (`0D 04`) needs other commands, so this driver doesn't work with it. The work stopped at this stage and the code isn't in this repo.

![Test image drawn by the ESP32](images/esp32-test-image.jpg)

## How it works

- Pad 6 (RESET) is tied to ground, so the original processor does nothing and its pins float.
- The high-voltage converter on the board stays in use. The screen controls it by itself.
- The screen uses SPI with one data line for both directions. DC low means a command, DC high means data.

## Wiring

For a 38-pin ESP32-WROOM-32 DevKit. Take the batteries out first. The pads are shown in the [pinout](pinout.md#all-pads-i-know), and you have to [check your board](pinout.md#check-your-board) before you connect anything.

| Pad | Signal | Resistor | ESP32 | Checked with |
|---|---|---|---|---|
| 18 | SCL | 1 kΩ | GPIO13 | working screen |
| 19 | SDA | 1 kΩ | GPIO14 | multimeter, working screen |
| 21 | CS | 1 kΩ | GPIO15 | working screen |
| 20 | DC | 1 kΩ | GPIO27 | working screen |
| 24 | RST | about 2.2 kΩ | GPIO26 | working screen |
| 6 | processor RESET | – | GND | multimeter |
| battery `+` | power | – | 3V3 | see below |
| G | ground | – | GND | |
| 11 | BUSY | 1 kΩ | GPIO25 | not connected |

- The working screen confirms the five lines together, not each one separately.
- The resistors limit the current if two outputs ever fight.
- Don't use GPIO12, it sets the flash voltage when the ESP32 starts.
- **3.3 V only.** 5 V kills the label.

![The breadboard setup from above](images/esp32-wiring.jpg)

**Where the 3.3 V went in:** the second battery `+` pad, marked `+` in the [pinout](pinout.md#all-pads-i-know). It's connected to battery `+`, just like pad 13.

> **One gap:** processor pin PC6 switches the screen's power, and it floats while the processor is in reset. The screen worked here anyway, and it isn't known why. If yours doesn't answer, check its power first.

## Settings that worked

| Setting | Value |
|---|---|
| SPI | in software, about 100 kHz |
| Driver | based on [SesEpaper](https://github.com/DocBigs-Lab/ses-imagotag-bwr-epaper) 2.2.0 by DocBigs-Lab |
| Other libraries | Adafruit GFX 1.11.11 or newer, Adafruit BusIO 1.16.1 or newer |
| Build | PlatformIO, Arduino framework, board `esp32dev` |
| Temperature sent to the screen | fixed 25 °C |

## Check the screen before drawing

These commands only read. They don't turn the high voltage on.

1. Reset the screen: RST high for 20 ms, low for 200 ms, high for 50 ms.
2. Send `0x70` and read 3 bytes. That's the screen ID, here `71 38 5A`.
3. Read it again, once with a pull-up on SDA and once with a pull-down. Two different values mean the line floats: check power, ground and the wires.
4. Send `0xB9` and read the screen's own memory (OTP). The first byte is empty, skip it. The next one has to be `0x17` for this screen.

The test program draws only if the ID and that byte match, so the picture means both were read correctly. The raw output wasn't saved. A wrong driver can damage the screen, so don't skip this check.

## BUSY and the refresh

BUSY tells the ESP32 when the refresh is done. The high voltage is on the whole time, so don't cut the power, press reset or upload new code before it ends.

Without BUSY wait a fixed 60 seconds. Don't read an unconnected pin: it can jump at any moment and the ESP32 would turn the high voltage off too early.

## What went wrong

- **The refresh "took" exactly 70.0 s.** That was a timeout in the code, not a measurement. BUSY wasn't connected, so the program waited until it gave up.
- **Pad 13 was taken for ground at first.** The multimeter said no: it's battery `+`. Connecting it to ground would have shorted the power.

![Status screen with "Ostatni refresh: 70.0 s", last refresh in Polish](images/esp32-status.jpg)

*`BUSY: ON` on the screen is only the setting in the program. The wire wasn't connected.*

## Not checked

- BUSY on pad 11.
- The real refresh time. SesEpaper gives 46.1 s for a similar screen with the same ID.
- The colours of this screen. The sticker says `E2581HS0G2`, but the black/white/red `E2581JS0G1` has the same ID.
- Home Assistant. An ESPHome config with these pins passed `esphome config`, but it was never flashed.
- Current draw and running for more than a few minutes.

## Why Zigbee replaced it

The next label had the four-colour screen. The pads for flashing were known by then, so its own processor could do the job: no ESP32, no wires, and it runs on batteries. Start with [flashing](flashing.md).
