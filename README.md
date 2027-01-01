# SES-imagotag V300 5.9" on Zigbee

[![tests](https://github.com/thmgpl/ses-imagotag-v300-zigbee-firmware/actions/workflows/tests.yml/badge.svg?branch=main)](https://github.com/thmgpl/ses-imagotag-v300-zigbee-firmware/actions/workflows/tests.yml)
[![License: GPL-3.0 for the firmware, MIT for the rest](https://img.shields.io/badge/license-GPL--3.0%20%2B%20MIT-blue)](#license)
[![Zigbee2MQTT converter](https://img.shields.io/badge/Zigbee2MQTT-converter-FFC135?logo=zigbee2mqtt&logoColor=white)](docs/zigbee2mqtt.md)
[![Home Assistant automations](https://img.shields.io/badge/Home%20Assistant-automations-18BCF2?logo=homeassistant&logoColor=white)](docs/home-assistant.md)
[![Rust, no_std](https://img.shields.io/badge/Rust-no__std-B7410E?logo=rust&logoColor=white)](docs/custom-code.md)
[![Chip: EFR32FG22](https://img.shields.io/badge/chip-EFR32FG22-555555)](docs/hardware.md)

Zigbee firmware for a used electronic shelf label. The label joins Zigbee2MQTT as a normal device and shows temperatures, text or any image from Home Assistant. It runs on its own processor and its own batteries.

> **Status:** works. The label in the photo runs on coin cells and gets a new screen every 30 minutes. Untested parts are listed [below](#not-tested-yet).

> [!CAUTION]
> **Everything here is at your own risk.** This is a hobby project with no warranty.
>
> - Flashing **erases the factory firmware for good**. There is no backup and no way back.
> - The label runs on 3.3 V. **5 V destroys it.**
> - The pinouts are **for reference only**. Check your own board with a multimeter.
> - Take the batteries out before you connect any wires.
> - Keep the coin cells away from children. Swallowing one can kill.
>
> Read [all the warnings](docs/warnings.md) before you start.

![The label on a printed stand, showing five temperatures with charts](docs/images/climate-screen.jpg)

| | |
|---|---|
| Label | SES-imagotag V300, 5.9", GU510 |
| Screen | 5.81", 720 × 256, **four colours**: white, black, yellow, red |
| Board | RFRTx035B (EDG3-0590-A) |
| Processor | Silicon Labs EFR32FG22, 256 KB flash, 32 KB RAM |
| Power | 5 × CR2450 |

## What it can do

- a climate screen with up to 5 sensors, 24 h charts, minimum and maximum. Home Assistant sends about 330 bytes of numbers and the label draws the rest
- up to 4 lines of text
- any 720 × 256 image in four colours
- battery voltage, chip temperature and screen status in Zigbee2MQTT
- firmware updates over Zigbee, with a way back if the new version doesn't work
- tapping it with an NFC phone sends an action to Zigbee2MQTT (not tested with a real phone yet)

What changed in each version: [changelog](CHANGELOG.md).

## Credits

The map of the test pads, the climate screen, the image storage, the bootloader and the flashing tool were made for this project. Other parts come from:

- [gecko-slide](https://github.com/steanlab/gecko-slide) (formerly SESoid) by steanlab: what the processor pins do, how to unlock the chip and how to talk to the four-colour screen. The code here is separate, in Rust and Python.
- [ZBee437](https://github.com/steanlab/ZBee437) by steanlab: the MQTT keys, the image format and about a fifth of the Zigbee2MQTT converter.
- [zigbee-rs](https://github.com/faronov/zigbee-rs) by faronov: the Zigbee stack, chip support and the base of the main loop and sleeping.
- [ses-imagotag-bwr-epaper](https://github.com/DocBigs-Lab/ses-imagotag-bwr-epaper) by DocBigs-Lab: the order of commands for the black/white/red screens.

Thanks to the authors. Licenses are in [THIRD-PARTY.md](zigbee/THIRD-PARTY.md).

## Pinout

![Bottom side of the board with the known pads](renders/pinout-bottom.png)

Flashing uses five of them:

| Label | Signal | Raspberry Pi Pico |
|---|---|---|
| pad 9 | SWCLK | pin 4 (GP2) |
| pad 8 | SWDIO | pin 5 (GP3) |
| pad 6 | RESET | pin 2 (GP1) |
| pad 13 or battery `+` | 3.3 V | pin 36 (3V3 OUT) |
| pad G or battery `−` | GND | pin 38 (GND) |

This is for reference only. The board has no printed pad numbers, so the ones here exist only in this project. Other boards can be different, so [check it with a multimeter](docs/pinout.md#check-your-board) first. The screen connector and the processor pins are in the [full pinout](docs/pinout.md) and [hardware](docs/hardware.md).

## Quick start

Read the [warnings](docs/warnings.md) first.

1. Check that you have the right board and solder 5 wires to a Raspberry Pi Pico: [pinout](docs/pinout.md).
2. Unlock the chip and flash it: [flashing](docs/flashing.md). This erases the factory firmware and there is no way to back it up.
3. Add the converter and pair the label: [Zigbee2MQTT](docs/zigbee2mqtt.md).
4. Add the climate screen and the battery alarm: [Home Assistant](docs/home-assistant.md).

## Documentation

- [Warnings](docs/warnings.md): read this first
- [Hardware](docs/hardware.md): board, chips, screen, memory map
- [Pinout](docs/pinout.md): test pads, processor pins, screen connector
- [Flashing](docs/flashing.md): the Pico, unlocking, first flash
- [Zigbee2MQTT](docs/zigbee2mqtt.md): converter, keys, sending images
- [Home Assistant](docs/home-assistant.md): climate screen, battery alarm
- [Updates](docs/updates.md): new firmware without wires
- [Your own code](docs/custom-code.md): what to change and where
- [ESP32](docs/esp32.md): an earlier version, the screen driven from an ESP32
- [Problems](docs/problems.md): fixes and things that went wrong
- [Printed stand](stand/README.md)

## Folders

| Folder | Content |
|---|---|
| `zigbee/release` | ready files: `.hex` for the wires, `.zigbee` for updates |
| `zigbee/tools` | flashing and build tools |
| `zigbee/zigbee2mqtt` | converter |
| `zigbee/home-assistant` | automations |
| `zigbee/firmware`, `bootloader`, `tag-core` | source code (Rust) |
| `renders` | drawings of the board |
| `stand` | STL of the stand |

Code comments and the start screen of the label are in Polish.

## Not tested yet

- Zigbee channels other than 11. The channel maths is covered by a test for all 16, but only 11 was used on a real label.
- The Zigbee firmware on black/white/red screens. It has a driver for them and leaves unknown screens alone.
- Battery life. The calculated value is about 1.5 years with 37 screens a day (somewhere between 1 and 2.5). The current hasn't been measured.
- NFC taps with a real phone.

## Related projects

Projects used here are in the [credits](#credits). Also worth a look:

- [OpenEPaperLink](https://github.com/OpenEPaperLink/OpenEPaperLink) and [ESL-Modding](https://github.com/BeatSkip/ESL-Modding): other labels, other chips

A search in December 2026 found no other Zigbee firmware for this label. If there is one, open an issue and it will be linked here.

## Note

The factory firmware isn't included here, and neither is anything decompiled from it. Serial numbers, barcodes and chip markings are covered in the photos.

This isn't an official SES-imagotag (VusionGroup) project and they have nothing to do with it. The names belong to their owners.

## License

- everything in `zigbee/`: GPL-3.0-or-later, see [zigbee/LICENSE](zigbee/LICENSE)
- the rest (docs, `stand/`): MIT, see [LICENSE](LICENSE)
