# Third-party code and information

| Project | License | What is used |
|---|---|---|
| [zigbee-rs](https://github.com/faronov/zigbee-rs) | MIT or Apache-2.0 | Zigbee stack and chip support. Downloaded during the build. The main loop and sleeping follow its `efr32mg22-sensor` example. `efr32s2-hal` is copied to `firmware/vendor` with one change: `channel_words` in `src/radio/xg22.rs` |
| [gecko-slide](https://github.com/steanlab/gecko-slide), formerly SESoid | GPL-3.0-or-later | what each processor pin does, unlock procedure, order of commands for the four-colour screen. Rewritten in Rust and Python |
| [ses-imagotag-bwr-epaper](https://github.com/DocBigs-Lab/ses-imagotag-bwr-epaper) | MIT | order of commands and timing for the black/white/red screens in `tag-core/src/epd.rs` |
| [ZBee437](https://github.com/steanlab/ZBee437) | MIT | MQTT keys, image format, numbers of the Zigbee commands and parts of the converter |
| [Barlow](https://github.com/jpt/barlow), [IBM Plex](https://github.com/IBM/plex) | OFL 1.1 | fonts of the climate screen, in `tools/fonts` with the [license](tools/fonts/OFL.txt) |
| [DejaVu](https://dejavu-fonts.github.io) | Bitstream Vera / DejaVu | bitmaps for the start screen and the text lines |

Used but not included: [debugprobe](https://github.com/raspberrypi/debugprobe) for the Pico (MIT), [pyOCD](https://github.com/pyocd/pyOCD) (Apache-2.0), the EFR32FG22 device pack from Silicon Labs.

The unlock procedure is described by Silicon Labs in AN1303.

## MIT license

It applies to zigbee-rs, ses-imagotag-bwr-epaper and ZBee437, with these notices:

- Copyright (c) 2026 The zigbee-rs contributors
- Copyright (c) 2026 DocBigs-Lab
- Copyright (c) 2026 Siarhei Besarab (steanlab)

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.
