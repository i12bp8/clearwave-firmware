# Transmitting with ClearWave

**If cable use triggered transmission, keep that radio off and stop live backup attempts.** Use only a verified current backup from that exact unit. The cable can trigger the transmit contact before any data arrives.

A press must last 30 ms before it can key the radio. A programming or viewer prefix cancels OnePush, disarms VOX and blocks PTT until six seconds after the last byte. Release PTT before a new press. Re-enable VOX on the radio if needed.

The idle receiver ignores bytes that cannot start a supported request. During transmission any serial activity still stops TX. A backup frame still blocks PTT from its first byte. The home screen shows “Serial link active” during the guard or “Release PTT first” if a fresh press is required.

On the main radio screen, green follows the receive audio gate and red indicates TX. The signal bars measure strength. A strong signal can still be muted by noise, interference or a tone mismatch.

> [!WARNING]
> **You are responsible for every transmission your radio makes.** Transmitting
> without the right licence, outside the bands your licence allows, above the
> power a service permits, or on frequencies used by aviation, marine,
> emergency, public-safety or other licensed services is illegal almost
> everywhere. It can endanger lives and lead to fines, confiscation of
> equipment or prosecution. ClearWave's band profiles and limits are a
> convenience, not legal advice. Check your own country's rules before you
> press PTT.

> [!CAUTION]
> The UV-K5 family has no transmit filtering suitable for every frequency it
> can tune. Outside the amateur 2 m and 70 cm bands it can produce strong
> harmonics and spurious emissions, even at low power. Unlock all and Legal
> limits Off remove the checks that keep you in the designed range.

The default image is receive-only. The optional transmit image has only been tested with simulated inputs. No physical transmission has been approved for this build.

## Setting up

Transmit settings are under **M 8**, or **Transmit** in Settings (**M 3**). A
new radio cannot transmit until you choose a band.

| Setting | Choices | Default |
| --- | --- | --- |
| Band | Receive only, Wide 137–600, USA ham, Europe ham, UK ham, Canada ham, 137–174 400–430, 137–174 400–438, PMR446, FRS GMRS MURS, Unlock all | Receive only |
| Power | 20 mW, 125 mW, 250 mW, 0.5 W, 1 W, 2 W, 5 W (seven levels, from the radio's own calibration) | 2 W |
| Time limit | 30 s, 1, 2, 3 or 5 min | 1 min |
| Legal limits | On, Off | On |
| Roger beep | Off, On | Off |
| PTT mode | Hold, OnePush, VOX | Hold after every restart |

Like every settings page: ▲▼ or a number picks a row. **M** opens the chooser
for Band, Power and Time limit (▲▼ choose, **M** applies, **EXIT** cancels) and
switches Legal limits directly. **EXIT** goes back.

### Band profiles

| Profile | Transmit range |
| --- | --- |
| Wide 137–600 | 137–600 MHz, the stock firmware's default |
| USA ham | 144–148 and 420–450 MHz |
| Europe ham | 144–146 and 430–440 MHz |
| UK ham | 144–146 and 430–440 MHz |
| Canada ham | 144–148 and 430–450 MHz |
| 137–174 400–430, 137–174 400–438 | the stock firmware's 430 and 438 profiles |
| PMR446 | 446.00625–446.19375 MHz |
| FRS GMRS MURS | 462.550–462.725, 467.550–467.725 MHz and the five MURS channels |
| **Unlock all** | **18–1300 MHz: the radio's whole range** |

### Legal limits

With **Legal limits On**, licence-free services are held to their legal power
and bandwidth: PMR446 at 0.5 W narrow FM, FRS/GMRS 462 MHz at 2 W, FRS
467 MHz at 0.5 W narrow FM, and MURS at 2 W. A higher power setting is lowered
automatically for those frequencies.

**Legal limits Off** sends your chosen power and filter on every frequency.
Licensed GMRS operators and some regions permit more than the licence-free
limits, and only you know which applies to you.

When Unlock all or Legal limits Off is in effect, the Transmit screen shows
**! YOUR LICENCE, YOUR RESPONSIBILITY**.

## Talking

Hold **PTT** on the home screen. The screen shows the transmit frequency,
elapsed seconds and power. Release PTT to listen again.

ClearWave will not transmit, and tells you why, when:

- no band is chosen (`Choose a band: M 8`),
- the frequency is outside the chosen band (`Not allowed on this band`),
- you are in a menu, entering digits or scanning (`Go to the home screen`),
- the channel is AM or USB (`Transmit uses FM`),
- the radio's power calibration is missing (`No power calibration`),
- a repeater offset would leave the radio's range (`Offset out of range`),
- PTT was already held at power-on (`Release PTT first`).

At the time limit, transmission stops (`Time limit reached`) and stays off
until you release PTT.

## Per channel and extras

- **Channel power, transmit lock and busy lock** come from each channel as CHIRP or UV Studio saved it. A channel power overrides the Power setting. Busy lock refuses while that channel is receiving (`Channel busy`). A channel with its transmit lock off may transmit outside your band profile, once a band is chosen.
- **1750 Hz:** hold the lower side key while transmitting to send the repeater tone burst instead of your voice.
- **Roger beep:** switch it on in Transmit, row 5. Two short tones follow each normal release, not a time-limit stop.
- **Time limit:** the last ten seconds count down on screen.
- **Low battery:** transmission is refused at the lowest battery level (`Battery too low`).

## Repeaters

ClearWave reads each channel's shift, offset and codes as CHIRP or UV Studio
saved them. The home screen summarises them, for example `-0.6 T88.5`:
transmit 600 kHz below, sending CTCSS 88.5 Hz. `D023` is a DCS code and
`D023I` an inverted one.

- **Transmit codes** are sent with your voice.
- **Receive codes** work as tone squelch: audio opens only when the station
  sends that code. Monitor (squelch 0) always opens.
- **Reverse** listens on the repeater input, to check whether you can work a
  station directly. Assign *Reverse* to a side key in Settings, Keys, and press it.
  The home screen shows `R` and the input frequency.

The heard tone or code appears under the frequency while a signal is open.
Use it to set up a repeater you have not used before.

## PTT mode and tones

Select row **6** under **M 8**. **M** opens the choices. Confirming a mode returns home. Check the mode indicator before using the radio. This selection lasts only for the current session.

- **Hold** requires continuous pressure on PTT.
- **OnePush** keeps transmission active after you release PTT. Tap PTT a second time or press **EXIT** to end it. The selected time limit still applies.
- **VOX** can start a transmission from ambient sound. Only confirm **Arm VOX?** when this is intended. It requires calibration and the transmit image. It ignores the first half second and inhibits voice activation during reception. Silence ends a burst. **EXIT** disarms it. A ten-second cutoff or a refusal also disarms it. The screen says **VOX ARMED** while enabled. Microphone gain adjustment and adjustable VOX sensitivity remain open.

During transmission, the numeric keys and ✱ send their DTMF tones. **F** sends #. **M**, **↑**, **↓** and the upper side key send A through D respectively. Release the tone key to restore voice. To read incoming tones use **M 5 07** from home. There is no automatic dialing or remote control.
