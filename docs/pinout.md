# Pinout

The pads aren't numbered on the board. The numbers here are my own, I counted the round pads in a photo of the bottom side. Use the pictures to find them.

> [!WARNING]
> **All pinouts and pictures here are for reference only.** They come from my board. Yours can be a different version with the pads somewhere else, and I could have made a mistake. [Check every pad yourself](#check-your-board) before you connect anything.
>
> Batteries out, and only 3.3 V. More in the [warnings](warnings.md).

## Check your board

Do this with the batteries out and nothing connected. Set the multimeter to continuity (beep).

1. Compare the whole pad layout with the pictures, not just one pad. If something is in a different place, stop.
2. Pad G and battery `−`: has to beep.
3. Pad 13 and battery `+`: has to beep.
4. Pad G and pad 13: must **not** beep.
5. After soldering, check that no wire touches the one next to it.
6. With the Pico connected, run `tag check` first. It only reads and changes nothing.

Pads 6, 8 and 9 go straight to the processor and are hard to check with a multimeter. For those you only have the layout and `tag check`.

## Flashing: 5 wires to a Pico

![Pads for flashing and the Pico pins](../renders/swd-wiring.png)

*Bottom side of the board, antenna on the left. Drawn from photos of my board, the real one is in [hardware](hardware.md). For reference only.*

| Label | Signal | Raspberry Pi Pico |
|---|---|---|
| pad 9 | SWCLK | pin 4 (GP2) |
| pad 8 | SWDIO | pin 5 (GP3) |
| pad 6 | RESET | pin 2 (GP1) |
| pad 13 or battery `+` | 3.3 V | pin 36 (3V3 OUT) |
| pad G or battery `−` | GND | pin 38 (GND) |

- The Pico powers the label, so the batteries have to be out.
- Don't mix up pin 36 with pin 37 (3V3_EN) or pin 40 (5 V). **5 V will kill the label.**
- If there is no connection, swap the wires on pads 8 and 9. That's safe to try.

## All pads I know

![Bottom side with pad numbers](../renders/pinout-bottom.png)

*The same side as above. Pads without a label are unknown. For reference only.*

| Pad | Signal | Processor pin |
|---|---|---|
| 6 | RESETn | 11 |
| 8 | SWDIO | 23 (PA2) |
| 9 | SWCLK | 22 (PA1) |
| 11 | screen BUSY | 28 (PA7) |
| 13 | battery `+` | – |
| + | battery `+`, second pad | – |
| 18 | screen SCL | 2 (PC1) |
| 19 | screen SDA | 1 (PC0) |
| 20 | screen DC | 4 (PC3) |
| 21 | screen CS | 3 (PC2) |
| 24 | screen RST | 5 (PC4) |
| 23 | unknown, not ground and not battery. Maybe screen power (PC6) | |
| G | GND | – |

### How the pads were checked

Two labels with the same board were used, one black and white and one with four colours.

- **19, 6 and 13:** with a multimeter on the black and white one. Pad 19 beeps with processor pin 1, pad 6 with pin 11 and pad 13 with battery `+`.
- **18, 19, 20, 21 and 24:** an [ESP32](esp32.md) connected to them drew a picture on the black and white one.
- **+:** connected to battery `+` on the black and white one. The ESP32 powered that label through it.
- **6, 8, 9 and 13:** flashing the four-colour one works through them.
- **11 (BUSY):** the pad itself wasn't tested. The firmware reads the same signal at the processor (PA7) and it works.

What each processor pin does comes from [gecko-slide](https://github.com/steanlab/gecko-slide).

You don't need the screen pads for flashing. They are useful if you want to look at the signals.

What the other processor pins do: [hardware](hardware.md#processor-pins).

## Screen connector

24 legs, the standard layout of Pervasive Displays (from the DocBigs docs):

| Leg | Signal |
|---|---|
| 2 | NGDRV, drives the converter transistor |
| 3 | RESE, converter current |
| 9 | BUSY |
| 10 | RST |
| 11 | DC |
| 12 | CS |
| 13 | SCL |
| 14 | SDA |
| 15, 16 | VDDIO, VDD (3.3 V) |
| 17 | GND |
| 20–24 | capacitors for VDH, VGH, VDL, VGL, VCOM |

**For reference only, I haven't checked this one on the board.** I also don't know which end is leg 1. Leg 17 should beep to battery `−`.

## Soldering

The pads are about 0.9 mm across and come off easily. A stiff wire works like a lever and can rip the pad off together with the trace.

- thin, soft wire (30 AWG or thin enamelled wire)
- flux, 330–350 °C, 1–2 seconds per pad
- glue or tape every wire down before you solder the next one
- disconnect the USB cable while soldering
