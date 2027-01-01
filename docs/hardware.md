# Hardware

What's inside the SES-imagotag V300 5.9". This comes from photos, a multimeter, datasheets, reading the chips over SWD and other people's public notes. Things I'm not sure about are marked.

![Board, top side](images/board-top.jpg)

![Board, bottom side](images/board-bottom.jpg)

*Chip markings and the number on the board are covered.*

## Check your screen

| | |
|---|---|
| Board | RFRTx035B (EDG3-0590-A) |
| Screen ID (command `0x70`) | `0D 04`, third byte `01` |
| Colours | white, black, yellow, red |
| Refresh | about 20 s |

The same board is also sold with other screens, and those need completely different commands. The Zigbee firmware reads the ID first and leaves a screen it doesn't know alone.

## Main parts

| Part | Function | Source |
|---|---|---|
| EFR32FG22 (`FG22 C121…`), QFN40 | processor and 2.4 GHz radio, Cortex-M33, 256 KB flash, 32 KB RAM | chip marking, SWD |
| 38.4 MHz crystal | processor and radio clock | photos, works |
| 32.768 kHz crystal | not used: the firmware times its sleep with the RC oscillator inside the processor (±3 %) | photos |
| Winbond W25Q40, 512 KB | external flash for images and updates, ID `EF 40 13` | read by the firmware |
| NXP NTAG I2C plus | NFC. The antenna is the coil on the bottom side | gecko-slide |
| Converter with one inductor | high voltage for the screen, controlled by the screen itself | photos, DocBigs |
| 24-pin FPC, 0.5 mm | screen connector | photos |
| Trace antenna | at the short end of the board, next to the processor | photos |
| 5 × CR2450 | in parallel, the processor runs straight from them | |

There is no LED and no button. I haven't found a serial port.

## Processor pins

What each pin does comes from gecko-slide's [`docs/HARDWARE.md`](https://github.com/steanlab/gecko-slide/blob/main/docs/HARDWARE.md). Which test pad goes to which pin is in the [pinout](pinout.md#how-the-pads-were-checked). The Zigbee firmware uses the same pins and works, except where noted. For reference only: [check your own board](pinout.md#check-your-board) before you connect anything.

![Processor pins and what they do](../renders/processor-pins.png)

*Seen from the top, antenna on the right. The pin numbers come from the EFR32FG22 data sheet (rev. 1.3, table 6.1). Pins without a label aren't covered here. For reference only.*

| Pin | Function |
|---|---|
| PC0 | screen SDA, one line for both directions |
| PC1 | screen SCL |
| PC2 | screen CS |
| PC3 | screen DC, LOW = command |
| PC4 | screen RST |
| PC6 | screen power, LOW = on |
| PA7 | screen BUSY, HIGH = ready |
| PA5, PA0, PB0, PA4 | external flash CS, CLK, MOSI, MISO |
| PA8 | NFC field detect, LOW = phone nearby (not tested). The phone's field powers this output, so the NFC chip needs no supply for it |
| PC5 | NFC chip power (not used by my firmware, the chip stays off) |
| PD2, PD3 | NFC chip SDA, SCL (not used by my firmware) |
| PA1, PA2 | SWCLK, SWDIO |
| RESETn | reset, pulled up inside the chip |

## Memory map with the Zigbee firmware

Processor flash:

| Address | Size | Content |
|---|---|---|
| `0x00000` | 8 KB | bootloader, installs updates |
| `0x02000` | up to 232 KB | firmware |
| `0x3C000` | 16 KB | Zigbee network keys |

External flash:

| Address | Size | Content |
|---|---|---|
| `0x00000` | 192 KB | update slot 0 |
| `0x30000` | 192 KB | update slot 1 |
| `0x60000` | 128 KB | two images, 64 KB each |

A new image always goes to the slot that isn't on the screen. If the transfer breaks, the old image is still there. The same goes for updates.

## Screen

- 720 × 256 pixels, 2 bits per pixel: `0` black, `1` white, `2` yellow, `3` red. One image is 46 080 bytes.
- 3-wire SPI, the firmware does it in software.
- The settings (voltages, timing) sit in the screen's own OTP memory. The firmware reads them and writes them back to the registers.
- During a refresh the high voltage is on. Don't cut the power in the middle of it, that can damage the screen.
- Full refresh only. Leave at least 3 minutes between screens. The Zigbee firmware doesn't enforce that.

## Not known yet

- part numbers of the transistor, diodes and inductor of the converter
- where the screen power switch is on the board
- the pads without a label in the [pinout](pinout.md#all-pads-i-know)
