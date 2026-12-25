# Warnings

Read this before you open the label.

> [!CAUTION]
> **You do everything at your own risk.** This is a hobby project. I tested it on my own label and I can't promise it works on yours. There is no warranty of any kind. If you break the label, the computer, your network or anything else, or if someone gets hurt, I'm not responsible for it.

| Danger | What to do |
|---|---|
| Factory firmware is gone after flashing | decide before `tag unlock`, later it's too late |
| Pads can be somewhere else on your board | the pinouts are for reference only, [check them yourself](pinout.md#check-your-board) |
| 5 V destroys the label | use only the Pico's 3V3 pin |
| Two power sources at once | take the batteries out before you connect wires |
| Coin cells | keep them away from children, replace all five together |
| High voltage on the screen | don't touch the board or cut the power during a refresh |
| Network key can be read from the label | don't give a paired label away |

## Things you can't undo

> [!WARNING]
> `tag unlock` erases the factory firmware. It can't be read out first, not even by this tool.

- The label will never work with a store system again.
- The warranty is gone, if there was any.
- Only do this to a label that belongs to you. Labels hanging in a shop belong to the shop.
- Check the board (`RFRTx035B`) and the chip (`FG22`, `C121…`) first. On a different one, stop.

## Electricity

> [!WARNING]
> **3.3 V only.** On the Pico that's pin 36. Pin 40 has 5 V and sits close to it.

- The pinouts and pictures are for reference only. Board versions can differ and I can be wrong. [Check your own board](pinout.md#check-your-board) with a multimeter before you connect anything.
- Check `+` and `−` twice. The label has no protection against swapped wires that I know of.
- Never connect the Pico with the batteries inside. That would charge them, and CR2450 cells must not be charged. They can leak, catch fire or burst.
- Unplug the USB cable before you solder or move a wire.
- Touch something grounded first. Static electricity can damage the chip.

## Screen

- The board makes a higher voltage for the screen during a refresh. Don't touch the parts next to the screen connector then.
- Don't cut the power during a refresh (about 20 seconds). It can damage the screen for good.
- Leave at least 3 minutes between refreshes.
- The screen is thin glass and the ribbon tears easily. Only plug or unplug the ribbon with the power off.

## Batteries

> [!CAUTION]
> **Coin cells are deadly for small children.** A swallowed cell can burn through the throat within two hours. If it happens, go to the emergency room right away and don't wait for symptoms. The label has five of them, so make sure a child can't open it.

- Put in five new cells of the same type and brand. They are connected in parallel, so a full cell pushes current into an empty one.
- Watch the polarity.
- Don't short them, heat them, solder to them or charge them.
- Used cells go to battery recycling.

## Soldering

- The iron is at about 350 °C. Work in a ventilated room and wash your hands afterwards, solder can contain lead.
- The pads come off easily. How to avoid that: [pinout](pinout.md#soldering).

## Your network

> [!IMPORTANT]
> After unlocking, the debug port stays open. Anyone who has the label and a few wires can read the key of your Zigbee network from it.

- Don't sell or give away a label that was in your network. `tag flash` leaves the key in place and I don't have a tool that wipes it. I also haven't checked if removing the label in Zigbee2MQTT does.
- Back up Zigbee2MQTT before you add a new converter.

## Radio

The changed firmware hasn't been through any radio or safety certification. The transmitter is set to the chip's maximum, 6 dBm. You are responsible for following the rules in your country, also after you change the power or the antenna.

## Don't rely on it

- Don't use the label for anything that matters for health, safety or money: medicine fridges, heating protection, alarms, prices.
- E-paper keeps the last picture without power. An old temperature looks the same as a new one, so check the time in the corner.
- The battery alarm needs Home Assistant, Zigbee2MQTT and the network to be running. It can miss a problem.

## Updates and your own code

- The first update over Zigbee has nothing to fall back to. Do it while the wires are still connected.
- Firmware you changed yourself can stop the label from starting or from taking updates. Then you need the wires again.

## No warranty

The licenses say the same thing in legal terms: the software comes "as is", without any warranty. See [LICENSE](../LICENSE) and [zigbee/LICENSE](../zigbee/LICENSE).

If you're not sure about something, don't connect it yet. Open an issue and ask.
