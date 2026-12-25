# Your own code

What you can change, and where. The first three don't need a new firmware.

| I want to change | Where | New firmware? |
|---|---|---|
| sensors, limits, schedule | [`climate-screen.yaml`](../zigbee/home-assistant/climate-screen.yaml) | no |
| the whole picture | send `custom_image` from any script, see [Zigbee2MQTT](zigbee2mqtt.md#your-own-image) | no |
| layout and fonts of the text lines | `renderText` in [`imagotag.mjs`](../zigbee/zigbee2mqtt/imagotag.mjs) | no |
| layout of the climate screen | [`tag-core/src/climate.rs`](../zigbee/tag-core/src/climate.rs) | yes |
| the small signature on the black panel | `SIGNATURE` in `climate.rs`, see [below](#signature) | yes |
| start screen | [`tag-core/src/splash.rs`](../zigbee/tag-core/src/splash.rs) | yes |
| battery percent and the lowest voltage | [`tag-core/src/battery.rs`](../zigbee/tag-core/src/battery.rs) | yes |
| pins, radio power | [`firmware/src/board.rs`](../zigbee/firmware/src/board.rs) | yes |
| new Zigbee attributes or commands | [`tag-core/src/cluster.rs`](../zigbee/tag-core/src/cluster.rs), [`firmware/src/profile.rs`](../zigbee/firmware/src/profile.rs) and the converter | yes |
| main loop, sleeping, NFC tap | [`firmware/src/main.rs`](../zigbee/firmware/src/main.rs), [`platform.rs`](../zigbee/firmware/src/platform.rs) | yes |

If you only want a different picture, start with `custom_image`. You can draw anything on the computer and never touch the firmware.

## How the code is split

| Folder | What it is |
|---|---|
| `tag-core` | everything that doesn't touch the hardware: drawing, image decoder, screen commands, image storage, update logic. It has tests that run on a PC |
| `firmware` | the program on the label: pins, radio, Zigbee, sleeping |
| `bootloader` | the first 8 KB. Installs updates or goes back to the previous version |
| `firmware/vendor/efr32s2-hal` | chip support from zigbee-rs with one fix for the radio, see [problems](problems.md#it-only-heard-channel-15) |

Other files worth knowing:

| File | Content |
|---|---|
| `tag-core/src/epd.rs` | screen commands for the four-colour screen and two black/white/red ones |
| `tag-core/src/image.rs` | image format and decoder |
| `tag-core/src/store.rs` | images in the external flash |
| `tag-core/src/update.rs` | memory map and update steps |
| `firmware/src/screen.rs` | when to draw and what to do when it fails |
| `firmware/src/diag.rs` | the numbers `tag status` reads |

## Drawing on the label

There isn't enough RAM for a whole image, so `climate.rs` draws one column of 256 pixels at a time and sends it straight to the screen. `draw` is called 720 times, once per column, and every helper (`text`, `fill`, `dot`) only draws the part that falls into the current column.

`draw_main` is the black panel, `draw_room` is one tile, `draw_chart` is the chart. Coordinates are in normal landscape pixels, 0,0 is the top left corner.

If you add new data, change the byte layout in three places: the comment and the decoder in `climate.rs`, and `encodeClimate` in `imagotag.mjs`. Raise the version byte, so an old label doesn't draw nonsense.

## Signature

`SIGNATURE` in `climate.rs` is the small text next to the big temperature. The font for it only has the letters of `thmg.pl`. For a different text:

1. put your letters in the `SIGN` line in [`generate_climate_fonts.ps1`](../zigbee/tools/generate_climate_fonts.ps1)
2. run the script (Windows only)
3. change `SIGNATURE`

An empty text (`""`) turns it off and needs no new font.

## Building

> [!WARNING]
> Your own firmware is at your own risk. If it doesn't start or can't take updates, you need the wires to fix it.

You need [Rust](https://rustup.rs). The right version is in `rust-toolchain.toml` and installs itself. The first build downloads zigbee-rs.

```
py -m pip install pyocd pyelftools
cd zigbee\tools
py build.py
```

You get a new `imagotag-zigbee.hex` and an `imagotag-zigbee-X.Y.Z.zigbee` in `zigbee/release`.

Raise `version` in `zigbee/firmware/Cargo.toml` first. The label only takes updates with a higher number.

A build in a different folder can differ by a few bytes from the files in `release`, because the folder ends up in the compiler's internal names.

Tests on the PC:

```
cd zigbee\tag-core
cargo test
```

## Limits

| | |
|---|---|
| Firmware | 232 KB, about 227 KB is used now |
| Update file | 188 KB compressed |
| RAM | 32 KB, the Zigbee stack needs most of it. The linker stops the build when less than 14 KB is left for the stack |
| Image | 61 440 bytes compressed |

There isn't much room for new features. If you need some, smaller fonts or a removed screen driver are the easiest places to save space.

A firmware made for a different label won't run here, even if it has the same chip.
