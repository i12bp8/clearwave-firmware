# Getting started

ClearWave is open-source software for the **Quansheng UV-K5(8) V3**. The base firmware handles everyday tuning, channels and scanning. You can add community apps later.

## Try a radio app

- [Open Spectrum](https://i12bp8.github.io/clearwave-site/?demo=spectrum). Use the arrows to tune. Press **M** and select **Show waterfall** to see how signals change over time.
- [Open FM Radio](https://i12bp8.github.io/clearwave-site/?demo=fm-radio). Use the arrows to tune between simulated stations.

The browser uses generated signals. Reception, audio quality and battery life need testing on a physical radio.

## Choose where to start

- **Just looking?** Try the [simulator](https://i12bp8.github.io/clearwave-site/). Its four sample channels and signals run in your browser. Nothing connects to your radio.
- **Ready to install?** Read [Check and install](lab.md) before connecting a cable. You’ll need the correct board, a backup and a recovery plan.
- **Already running ClearWave?** [Add FM Radio](install-apps.md) or [build your own app](apps.md).

## Three keys to remember

**M** opens the menu and confirms a choice. **EXIT** goes back. **F** brings you home from a menu. When you see **M 5**, press M first, release it, then press 5.

A frequency is a place on the dial. A channel is a saved frequency with a name and settings. A scan checks several places in turn and pauses when it hears activity.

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

Press **M** then **0** to switch between two tuning positions, A and B. **M** then **3** opens Settings for Dual or Full Watch, screen polarity, backlight timeout and scan resume delay. In the simulator, use Save settings to keep your preferences.

## Find installed apps

Press **M 5**. A new radio shows *Install apps from Lab*. Follow [Add FM Radio](install-apps.md) to fill your first slot. Only installed packages appear on the radio. **M 6** opens Channel bank.

## Keep simulator settings

Open Keyboard & simulator controls and choose **Save settings**. The browser keeps two local copies so a damaged save can fall back to the previous one. Reset reloads saved preferences. Forget settings clears both copies and returns to defaults.

The simulator saves display, light, keypad, squelch, watch, scan options, custom range and favorites. A changed channel identity invalidates its pin. The newest 12 detections are saved with your preferences. Bank selection and current tuning are temporary. This browser control never writes to the connected radio.

## Preview push to talk

Hold the long side button on the simulator from Home. The default receive-only profile shows why transmission is blocked. The simulator uses no microphone or radio connection. You can try OnePush in the simulator under **M 8** on row 6. With a band selected, tap once to start and again to stop.
