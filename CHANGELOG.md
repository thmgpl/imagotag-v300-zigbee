# Changelog

## Unreleased

- Docs: [driving the screen from an ESP32](docs/esp32.md), an earlier version.
- Docs: a drawing of the processor pins in [hardware](docs/hardware.md).
- Docs: the [pinout](docs/pinout.md) drawing now shows a second battery `+` pad.

## 0.2.5 - 2026-12-30

- Fixed: the screen's voltage converter always gets its full 6 seconds to discharge. A restart during a refresh now waits until the refresh ends and shuts the converter down first.
- Fixed: the external flash ignored the sleep command when it was still busy. The command now waits until the flash is ready.
- `zigbee/release` has the 0.2.5 file for updates over Zigbee. The `.hex` for the wires stays at 0.2.4: flash it first, then update.
- Battery alarm: shows the real time of the last contact, also after a Home Assistant restart. It needs "Last seen" turned on in Zigbee2MQTT, see [Home Assistant](docs/home-assistant.md).
- Docs: how the test pads were checked, how to prepare photos, corrected note about the sleep clock.

## 0.2.4 - 2026-12-29

First public release.

- **Climate screen:** up to 5 sensors with 24 h charts. The label gets only numbers and draws the screen itself.
- **Text and images:** up to 4 lines of text or any 720 × 256 image in four colours. An interrupted upload doesn't spoil the picture on the screen.
- **Updates over Zigbee:** a bootloader and two copies of the program. If the new version doesn't work, the old one comes back.
- **Flashing tool** for a Raspberry Pi Pico: check, unlock, flash and status.
- **Zigbee2MQTT converter** and two Home Assistant automations: climate screen and battery alarm.
- **Map of the test pads** and a printed stand.
- 42 tests of the drawing, image and update code.
