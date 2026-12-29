# Home Assistant

![Climate screen](images/climate-screen.jpg)

## Climate screen

You need Home Assistant 2025.6 or newer, because the automation uses `recorder.get_statistics`. The sensors need long-term statistics (`state_class: measurement`). Normal temperature sensors have that.

1. Settings → Automations → Create → three dots → Edit in YAML.
2. Paste [`climate-screen.yaml`](../zigbee/home-assistant/climate-screen.yaml).
3. Change the top part: the name of the label in Zigbee2MQTT, your sensors, names and limits.
4. Save and press "Run" to see the first screen right away.

If your MQTT base topic isn't `zigbee2mqtt`, change it in `topic`.

| Setting | Meaning |
|---|---|
| `tags` | names of the labels. Several names = the same screen on each |
| `day_from`, `day_to` | a new screen every 30 minutes between these hours |
| `night_hours` | at night only at these full hours |
| `hours` | length of the chart, 1–168 |
| `rotation` | `"0"` or `"180"` |
| `sensors` | up to 5. The first one goes on the black panel |

How to read the screen:

- The triangles are the maximum and minimum from the chart.
- The dot at the end of the chart is now.
- The time in the corner is the time of the last data. If it stands still, the label isn't getting anything.
- Red temperature: below `min` or above `max`. On the chart only those hours are red.
- Red humidity: above `max_humidity`.

With the default settings that's 37 screens a day. One screen is about 330 bytes. The same view sent as an image would be about 10.5 KB, that's why the label draws it itself.

## Battery alarm

[`tag-alarm.yaml`](../zigbee/home-assistant/tag-alarm.yaml), added the same way. Replace `eink_tag` with the name of your label.

It needs the time of the last message from the label:

1. In Zigbee2MQTT open Settings, Advanced and set "Last seen" to `ISO_8601_local`. Restart Zigbee2MQTT.
2. In Home Assistant enable the entity `sensor.eink_tag_last_seen`. It's disabled by default.

It shows a notification in Home Assistant when:

- the label was silent or drew no new screen for 3 hours (battery, range, screen error, or the first automation is off)
- the voltage was below 2.6 V for an hour

It works between 8:00 and 23:00. To also get it on your phone, put a notify entity in `also_notify`.

E-paper keeps the last picture without power, so a label with an empty battery looks fine at first glance. That's why I added this. It's a reminder, not a safety device.
