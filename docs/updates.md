# Updates over Zigbee

After the first flash you don't need the wires any more.

1. In Zigbee2MQTT open the OTA tab and pick an update from your own file for the label.
2. Choose `imagotag-zigbee-X.Y.Z.zigbee`. The version has to be higher than the one on the label.
3. Wait. The download took 50–70 minutes in my two tries. The label works normally in the meantime.
4. The label restarts, installs the new version in about 20 seconds and goes back to the network.

I updated 0.2.2 → 0.2.3 → 0.2.4 this way, the second time on batteries.

> [!WARNING]
> Don't take the batteries out during the installation, and do the [first update](#the-first-update) while the wires are still connected.

## What can go wrong

- The label checks the checksum of the whole file before it erases the old firmware.
- If the power goes out during the installation, it finishes at the next start.
- The new version has to join the network. If it doesn't, the fifth start brings back the previous one. A version that hangs restarts by itself. If it runs but doesn't connect, take the batteries out and put them back a few times.
- Below 2.5 V the label doesn't start a download.

## The first update

The version you flash over the wires has no copy in the external flash, so after the first update there is nothing to go back to. Do one update while the wires are still there. From the second one on, the previous version is always kept.

## Making an update file

```
.\tag pack program.hex --version 0.3.0
```

The program has to:

- be linked for address `0x2000`
- fit in 232 KB, and in 188 KB after compression
- be able to take updates itself, otherwise the next change needs the wires again

[`build.py`](custom-code.md#building) does this by itself. The label only accepts files made for this board. Files for other labels won't work.
