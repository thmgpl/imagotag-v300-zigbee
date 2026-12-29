# Changelog

## Unreleased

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
