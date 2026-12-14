# Find a signal

![Emulated LCD showing a scan, list entry and a received CTCSS tone](scan-preview.png)

Press the upper side key twice to scan again with your last choice. In the simulator press **S** twice. Use **M** then **4** to choose a different scan.

| Choose | What happens when you press M |
| --- | --- |
| Channels | Checks saved channels in the selected list |
| VHF | Sweeps 144 to 146 MHz |
| UHF | Sweeps 430 to 440 MHz |
| Custom range | Asks for limits or starts the range you entered earlier |

## Scan just your favorites

From home press **✱**, highlight a channel and press the upper side key to pin it. Repeat for other stations. Press **EXIT**, **M**, **4**. Highlight Channels and press **✱**. Pick Favorites with the arrows and press **M** twice. The number beside each list counts assigned channels.

During a channel scan, **1** switches to the next populated list and clears temporary skips. Press **0** to undo the most recent skip before switching lists.

## Jump to a list while scanning

During a channel scan press **2**, then two digits. For example, **2 0 7** selects list 7. The bottom line shows the digits as you enter them. Press **EXIT** to cancel entry and keep scanning.

| Digits | List |
| --- | --- |
| 00 | All eligible channels |
| 01–24 | A numbered list |
| 25 | Mix |
| 26 | Favorites |

Switching lists clears temporary skips. An empty or invalid list leaves the current scan and skips intact. While listening, the signal meter replaces the progress line and a detected CTCSS tone or DCS code replaces the channel label.

## Stay or move on

When you hear something, press **M** to stay there. Press **✱** to skip it for this scan. Press **EXIT** to restore your original station.

## Resume after a restart

If the last save captured an active scan, startup asks **Resume scan?** Press **M** to continue from the saved channel or frequency in the saved direction. **EXIT** dismisses the prompt and keeps the normal startup station. Temporary skips reset.

Allow two quiet seconds after starting or stopping a scan for the radio to save. A scan holding on a signal waits to save until it resumes or you stop it. After stopping on a busy channel, allow ten seconds without input. A power cut before the save can leave the previous choice in place. In the simulator, click **Save settings** during a scan and reload the page to try this.

## If scanning stops on noise

Press **EXIT**, then **F** to open Tune. Squelch uses the radio’s factory settings for signal strength, noise and short bursts of interference. You may see signal bars while the speaker stays muted. Zero keeps audio open for monitoring. While scanning, ClearWave temporarily uses level one if squelch is zero. Your original level returns when the scan ends. Press **3** to try a moderate level, then **EXIT**. Start scanning again.

## Use your own limits

Choose **Custom range**. Enter **145500** then **M**, and **145600** then **M**. Press **M** to start. To change either limit later, press **✱** on that row. To change the spacing between frequencies, go home and press **F**, **↓**, **M**. Use the arrows and press **M** to apply.

## Keep an ear on a favorite

Pin one or two channels with the upper side key in Channels. Open Scan and press **2** before starting. Choose **Priority 1** for your first favorite or **Priority 1+2** for both. Press **2** again to return to Off.

ClearWave checks one favorite every four regular stops, alternating between the two when both are selected. It waits for the current call to finish. A priority check can take you outside your selected list or range. The progress bar stays in place. Press **M** to keep the favorite, **✱** to skip it or **EXIT** to end the scan and return to your original station.

## Choose when to move on

From home press **M 3 5 M** to edit Scan resume. Pick a shortcut, adjust with the arrows and press **M** to apply. **EXIT** cancels the edit.

| Key | Behavior |
| --- | --- |
| 0 | Move on as soon as the signal ends |
| 1 | Wait for silence, then pause for a reply. Starts at one second, adjustable from 0.25 to 20 seconds |
| 2 | Listen for a fixed time from first detection, even if the signal continues. Adjustable from 5 to 120 seconds in five-second steps |
| 3 | End the scan on the first signal and keep that station |

Wait is useful for conversations. Timer lets a scan move past continuous noise. Stop also applies to priority checks.
