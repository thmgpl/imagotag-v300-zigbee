# Zigbee firmware

| Folder | Content |
|---|---|
| `release` | ready files: 0.2.4 for the wires (`.hex`), 0.2.5 for updates over Zigbee |
| `tools` | `tag` (flashing), `build.py`, font generators |
| `zigbee2mqtt` | converter |
| `home-assistant` | climate screen and battery alarm |
| `firmware` | program on the label |
| `bootloader` | installs updates |
| `tag-core` | drawing, images, screen commands, tests |

Read the [warnings](../docs/warnings.md), then start with [flashing](../docs/flashing.md). If you want to change something, see [your own code](../docs/custom-code.md).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). The order of commands for the four-colour screen and the pin map come from gecko-slide (formerly SESoid), which is GPL, so this folder has the same license. `firmware/vendor/efr32s2-hal` keeps its own (MIT or Apache-2.0). Everything I used is listed in [THIRD-PARTY.md](THIRD-PARTY.md).
