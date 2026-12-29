# Zigbee2MQTT

## Pairing

1. Copy [`imagotag.mjs`](../zigbee/zigbee2mqtt/imagotag.mjs) to the `external_converters` folder in your Zigbee2MQTT data folder and restart Zigbee2MQTT. In version 2 you can also paste it in the frontend, in the external converters settings.
2. Turn on "Permit join".
3. Power the label. If it isn't in a network yet, it looks for one after start.

The label shows up as `RFRTx035B` from SES-imagotag. It's a sleepy end device: it asks its router for data every 5 seconds, so everything takes a moment.

## What you can send

Topic: `zigbee2mqtt/<name>/set`

| Key | What it does |
|---|---|
| `line1` … `line4` | text, or `Label\|Value`, for example `Living room\|21.5 °C` |
| `accent` | colour of the first line and of values: `normal`, `red`, `yellow` |
| `invert` | black background |
| `rotation` | `0`, `90`, `180`, `270` |
| `climate` | climate screen, see [below](#climate-screen) |
| `custom_image` | your own image, see [below](#your-own-image) |
| `redraw` | draws the stored image again |

Send all lines in one message, then the screen refreshes once:

```json
{"line1": "Living room", "line2": "Temperature|21.5 °C", "line3": "Humidity|47 %", "accent": "red"}
```

The converter draws the text and sends it as an image. An image like that is 3–5 KB and needs about 1–1.5 minutes, then the screen refreshes for about 20 seconds. If you send something new in the meantime, the older one is dropped and the log says `replaced by a newer image`. That's not an error.

## What you get back

| Key | Meaning |
|---|---|
| `voltage`, `battery` | mV and percent. 3.0 V is 100 %, 2.7 V is 30 %, 2.5 V is 10 % |
| `panel_status` | `ok`, `refreshing`, `low_battery_skip`, `busy_timeout`, `image_error`, `panel_unknown` |
| `refresh_seq` | goes up with every screen drawn. Good for checking that the label is alive |
| `panel_temp` | chip temperature |
| `panel_timeouts` | how many times the screen didn't finish in time |
| `panel_colors`, `panel_type` | what the firmware found |
| `action` | `nfc_tap` when a phone touches the label (not tested with a phone yet) |

Voltage is reported when it changes by 20 mV, at most every 10 minutes and at least every 6 hours. Below 2.35 V the label doesn't refresh the screen any more.

## Your own image

`custom_image` takes base64. The raw image is 720 × 256, one byte per pixel, row by row (184 320 bytes):

| Value | Colour |
|---|---|
| 0 | black |
| 1 | white |
| 2 | yellow |
| 3 | red |

This example draws a red box, a yellow box and a black line, and prints the message for the `set` topic:

```python
import base64, json

W, H = 720, 256
BLACK, WHITE, YELLOW, RED = range(4)
pixels = bytearray([WHITE]) * (W * H)

def box(x, y, w, h, colour):
    for row in range(y, y + h):
        pixels[row * W + x:row * W + x + w] = bytes([colour]) * w

box(40, 40, 300, 176, RED)
box(380, 40, 300, 176, YELLOW)
box(0, 126, W, 4, BLACK)

print(json.dumps({"custom_image": base64.b64encode(pixels).decode()}))
```

For rotation send `{"custom_image": {"data": "...", "rotation": "180"}}`. With `90` and `270` the image is 256 wide and 720 high.

The converter compresses the image. Large areas of one colour are cheap. Photos and dithering are not: an image can take up to 60 KB and that means many minutes on air.

### Photos

The label and the converter don't change the colours, every pixel is drawn exactly as sent. You have to turn a photo into the four colours yourself, with dithering.

Brighten the photo first. Dithered areas come out darker on this kind of screen than the numbers say: according to the [gecko-slide](https://github.com/steanlab/gecko-slide) author a 50% black and white checkerboard reflects about 31% of the light, not 50%. I haven't measured it myself. Lines, text and areas of one colour don't need this.

## Climate screen

Normally the [Home Assistant automation](home-assistant.md) sends this. If you want to send it from somewhere else:

```json
{
  "climate": {
    "time": "15:00",
    "hours": 24,
    "rotation": "0",
    "sensors": [
      {"name": "OUTSIDE", "value": 3.9, "humidity": 95, "history": [[1440, 3.1], [720, 2.9], [0, 3.9]]},
      {"name": "LIVING", "value": 19.9, "humidity": 45, "min": 18, "max": 26, "max_humidity": 65,
       "history": [[1440, 18.0], [720, 23.3], [0, 19.9]]}
    ]
  }
}
```

- 1 to 5 sensors. The first one goes on the big black panel.
- `history` is a list of `[minutes ago, value]`. The converter turns it into 48 points. Without it there is no chart.
- `min`, `max` and `max_humidity` are optional. Outside of them the number and that part of the chart turn red.

## How the image gets there

One Zigbee packet carries 52 bytes of the image. The converter sends `imgBegin`, then the packets, then `imgEnd`. The label writes them to its external flash, checks the CRC and only then draws. A lost packet is sent again, and if the label disappears for a while, the converter starts over for up to 20 minutes.

The cluster is `0xFC00`. All attributes and commands are in [`cluster.rs`](../zigbee/tag-core/src/cluster.rs).
