# Problems

## Fixes

| Symptom | What to do |
|---|---|
| `tag check` can't connect | check that pad 13 has about 3.3 V, swap pads 8 and 9, try `.\tag --freq 50000 check` |
| `unlock` worked, `flash` doesn't | disconnect the power for 5 seconds and try again |
| `tag status` can't connect | it only works for 30 minutes after power-on. Restart the label |
| the screen doesn't change | `tag status`, rows "Panel", "Screen" and "BUSY line" |
| the label doesn't pair | `tag status`, rows "Network" and "Network event". Move it closer to the coordinator |
| paired, but some values are empty | press "Reconfigure" in Zigbee2MQTT |
| update failed | `tag status`, rows "Firmware version" and "Update" |
| log says `replaced by a newer image` | normal, you sent something new before the last image was done |
| `low_battery_skip` | below 2.35 V, new batteries |

## What went wrong for me

### It only heard channel 15

Versions 0.2.0 and 0.2.1 started, drew the start screen and never joined my network. The radio driver used one fixed clock setting for the receiver, and that setting is only right for channel 15. My network is on channel 11.

The fix is `channel_words` in [`xg22.rs`](../zigbee/firmware/vendor/efr32s2-hal/src/radio/xg22.rs). It calculates the setting for every channel. Since 0.2.2 pairing works. If you use zigbee-rs on an EFR32xG22, check this first.

### The chip doesn't stop after reset

Normally a programmer resets the chip and stops it before the first instruction. This one just starts the program. The flashing tool stops it while it's running and sets the registers by hand.

There was one more trap: the running firmware sets a stack limit, and with that limit the small program that writes the flash can't run. The tool clears it first.
