# Flashing

The first flash needs 5 wires. After that, new versions go [over Zigbee](updates.md).

> [!CAUTION]
> **At your own risk.** Step 5 erases the factory firmware and nothing brings it back. 5 V or batteries left inside can destroy the label or be dangerous. Read the [warnings](warnings.md) first.

## Before you start

- **You lose the factory firmware.** These labels come with the debug port locked. The lock comes off only together with the whole program and there is no way to read it out first. The label won't work with a store system again.
- **Check the chip.** It should say `FG22` and `C121…`. If it says something else, stop here.
- **Take the batteries out.**

You need:

- a Raspberry Pi Pico with an RP2040 (not the Pico 2, the file below is for the first one)
- a soldering iron, thin wire, a multimeter
- a PC with Python 3. I used Windows. `tag.cmd` is a Windows shortcut, on Linux use `python3 tag.py` instead (not tested)

## 1. Turn the Pico into a programmer

1. Download `debugprobe_on_pico.uf2` from [debugprobe 2.3.1](https://github.com/raspberrypi/debugprobe/releases/tag/debugprobe-v2.3.1).
2. Hold BOOTSEL, plug the Pico into USB and copy the file to the drive that shows up.

## 2. Install the tools

```
py -m pip install pyocd
```

Download the [chip description from Silicon Labs](https://www.silabs.com/documents/public/cmsis-packs/SiliconLabs.GeckoPlatform_EFR32FG22_DFP.2025.12.1.pack) (11 MB) and put the `.pack` file in `zigbee/tools`.

## 3. Connect the label

> [!WARNING]
> Batteries out, USB cable unplugged. Pin 36 (3.3 V), never pin 40 (5 V).

5 wires, see [pinout](pinout.md#flashing-5-wires-to-a-pico). The pictures are for reference only, so [check your board](pinout.md#check-your-board) with a multimeter first.

## 4. Check the lock

In the `zigbee/tools` folder:

```
.\tag check
```

This changes nothing. If it prints the state of the lock, the wires are fine.

## 5. Unlock (can't be undone)

> [!CAUTION]
> This is the last moment to change your mind. After this step the original firmware is gone.

```
.\tag unlock
```

It asks you to type `ERASE`. Then unplug the USB cable for 5 seconds, plug it back in and run `.\tag check` again. It should say `Debug lock: OFF`.

## 6. Flash

```
.\tag flash
```

The tool writes `zigbee/release/imagotag-zigbee.hex`, reads it back and compares. After 30–60 seconds the start screen shows up: "ETYKIETA ZIGBEE GOTOWA" (Zigbee label ready), the screen type, the label's Zigbee address and a colour sample.

If the screen ribbon was unplugged, disconnect the power, plug the ribbon in and connect the power again.

## 7. See what it's doing

```
.\tag status
```

It shows the version, battery, screen, Zigbee network and the last error. This works for the first 30 minutes after power-on. Later the label turns debugging off to save the battery.

Don't post the output anywhere without removing the IEEE address, it's unique to your label.

## Before you unsolder the wires

Pair the label ([Zigbee2MQTT](zigbee2mqtt.md)) and do one [update over Zigbee](updates.md#the-first-update). Only then does the label have a second copy of the firmware to fall back to.

## All commands

| Command | What it does |
|---|---|
| `check` | reads the lock, changes nothing |
| `unlock` | erases everything and removes the lock |
| `flash [file.hex]` | writes the firmware. The network keys stay, so a paired label stays paired |
| `status` | what the firmware is doing |
| `pack [file.hex]` | makes a `.zigbee` file for updates |

`--freq 50000` before the command slows the connection down, for example `.\tag --freq 50000 check`. It helps with long or bad wires.
