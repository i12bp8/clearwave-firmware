# Getting started

ClearWave is experimental open-source firmware for the **Quansheng UV-K5(8) V3** with a PY32F071. Try the [simulator](https://i12bp8.github.io/clearwave-site/) first. The four named channels and signal readings are examples. Nothing in the simulator connects to your radio.

## Where should I start?

- **Exploring the radio** — try the channel and scan exercises below. Use the on-screen buttons or a keyboard.
- **Coming from another firmware** — read [Connect a radio](lab.md) before opening the installer. Remote needs ClearWave on the radio.
- **Building an app** — follow [Build an app](apps.md) to run Channel Scout with simulated signals. No cable required.

## Find your first channel

1. Open the [simulator](https://i12bp8.github.io/clearwave-site/) and press **✱**.
2. Move to **Lookout** with **↓** and press **M**.
3. Press **↑** to move to the next saved channel. Press **✱** twice and **M** to return to Lookout. Repeat to switch back.

The number at the top of Channels is the saved memory number. To jump straight to Lookout, press **✱**, enter **21** and press **M**. Gaps are normal. A row’s position in the list can differ from its memory number.

## Scan and listen

Press **M** then **4**, or use **S** on your keyboard. Select **Channels** and press **M**. The simulator has a station on Ridge. Turn the signal slider down to zero under Keyboard & simulator controls to see the scan move on.

| Key | During a scan |
| --- | --- |
| ↑ or ↓ | Move immediately in that direction |
| ✱ | Skip this position until the next scan |
| M | Keep the current frequency or channel |
| EXIT | Restore the starting channel |

To scan part of a band, choose **Custom range**. Enter **145500** and press **M** for the lower limit, then **145600** and **M** for the upper limit. Press **M** to begin. Press **✱** on that row to edit it again.

## Make quick adjustments

Press **F** to open Tune. Choose **Step** with **↓**, then press **M**. Use **↑** or **↓** and press **M** to apply. Press **EXIT** while editing to discard a change. **F** returns home from menus.

Press **M** then **0** to switch between two tuning positions, A and B. **M** then **3** opens Settings for Dual or Full Watch, screen polarity, backlight timeout and scan resume delay. Changes last for the current session.

## Try an app

Press **M 5** for Apps. Try **✱** to switch groups or use the arrows to browse. Type **08** from any group to open Stopwatch. **M** starts or pauses it. Press **0** while paused to reset. **EXIT** closes the app and returns to Apps. Press **1** to preview matching apps, then **0** for Counter.

## Find a nearby signal

Press **M 5 01** for Spectrum. The receiver goes quiet while it samples 31 frequencies around your station using your tuning step. Let it sweep, then press **✱** to freeze on the strongest sampled peak. Use the arrows to move the cursor. **M** tunes there, **✱** resumes and **EXIT** restores your station.

## Return to something you heard

Press **M 5 03** for Last heard. Use the arrows to review up to 32 recent detections and press **M** to listen. The list pauses while you read it. Noise can trigger a detection. Monitor and Spectrum are excluded. Press **✱** to filter by memory, frequency, signal strength or this session.

## Set a countdown while listening

Press **M 5 09**. Enter minutes and seconds, for example **130** for one minute and thirty seconds. Press **M** to start or pause. Press **F** to keep listening while the timer runs. A dot in Apps marks a minimized tool. Reopen it with the same shortcut.

When time is up, Home shows a silent notice. Press **EXIT** on Home to clear it or reopen Countdown and press **M** to repeat. **EXIT** inside an app closes it. Countdown, Stopwatch and Counter keep their state when minimized until power off.

## Keep simulator settings

Open Keyboard & simulator controls and choose **Save settings**. The browser keeps two local copies so a damaged save can fall back to the previous one. Reset reloads saved preferences. Forget settings clears both copies and returns to defaults.

The simulator saves display, light, keypad, squelch, watch, scan options, custom range and favorites. A changed channel identity invalidates its pin. The newest 12 detections are saved with your preferences. Bank selection, current tuning and running timers are temporary. This browser control never writes to the connected radio.

## Preview push to talk

Hold the long side button on the simulator from Home. The default receive-only profile shows why transmission is blocked. The simulator uses no microphone or radio connection. You can try OnePush in the simulator under **M 8** on row 6. With a band selected, tap once to start and again to stop.
