# Keypad guide

The radio shows the logo for 1.5 seconds while it starts. Press **EXIT** to skip it.

From home, press **M** and a number. You can also press **M**, scroll with **↑** or **↓**, then press **M** again. **EXIT** cancels an edit or goes back. If you opened a shortcut from home, EXIT returns home. **F** takes you home from a menu.

| Keys | Destination | What to do next |
| --- | --- | --- |
| M 0 | Switch A and B | Check the active letter before tuning |
| M 1 or ✱ | Channels | Scroll or type a memory number, then press M |
| ✱ ✱ | Recent | Press M to return to your previous saved channel |
| M 2 or F | Tune | Choose squelch, tuning step, filter or mode |
| M 3 | Settings | Watch, screen, backlight, brightness, scan resume and speed, and the Sound, Keys, Battery, Transmit, Channel bank and About pages |
| M ✱ | Keypad lock | Repeat to unlock |
| M 3 8 M | Keys | Set auto lock and side shortcuts (✱ in Settings also opens it) |
| M 4 | Scan | Choose channels, a preset or a custom range |
| M 5 | Apps | Browse installed apps or enter the two digits beside a title |
| M 6 or M 3 ↑ ↑ M | Channel bank | Preview with 1–5 and press M to open |
| M 7 | Battery | Home readout, light on receive, battery saver, auto off, charge and pack. Also in Settings |
| M 8 | Transmit | Band, power, time limit, legal limits, roger beep and PTT mode. Also in Settings. See [the transmit guide](transmit.md) |
| M 9 | Edit channel | Save the current frequency as a channel, rename, scan list or delete |

Press the upper side key twice to start your last scan. Press it again to return. By default the lower side key acts like **F**. In the simulator, **S** works like the upper side key. PTT follows the same transmit rules as the radio but only shows the screen; nothing is sent.

## Find an app

Press **M 5**. A fresh library says *Install apps from Lab*. Add an app in [Radio Lab](https://i12bp8.github.io/clearwave-site/lab/#apps). The radio lists only installed ClearWave apps. Use **↑ ↓** and **M**, or enter the two digits on the right, from **01** to **64**. Numbers follow display order and may change after a removal. **✱** jumps forward three rows. **EXIT** closes a running app.

The firmware includes no apps. An update keeps existing installed packages. The upper side key after M also opens Apps.

## How settings work

Use **F** and a digit for squelch, **F ✱** for Sound or **F** then the upper side key to change the tuning step. In Settings the upper side key jumps between Display, Radio and System. **M** then the upper side key opens Apps.

Every settings page works the same way. **↑** and **↓** choose a row, or press its number. Then **M**:

- **switches** a two-way setting such as Screen, Bandwidth, Light on RX or Legal limits,
- **opens the chooser** for anything with more choices. The current value is in the middle, the next one above and the previous one below. **↑** and **↓** move, **M** applies and **EXIT** cancels,
- **opens the page** for rows marked `>`.

The bottom line always says what **M** does on the highlighted row. **EXIT** goes back one page, and **F** goes home. The radio saves settings after two seconds without input on a quiet channel. If audio stays open, allow ten seconds after your last key press before switching off. Exit any foreground app and stop a held scan first. Saves also wait during transmission.

## Edit channels

Press **M 9**. *Save as new channel* stores the current frequency, mode, filter, step and repeater settings in the first free channel, then asks for a name. Type it like a phone keypad: **2** is A, press it again within a second for B, then C. **↑** and **↓** also step through letters, **✱** deletes, **M** saves. *Name*, *Scan list* and *Delete* change the channel you are on. CHIRP and UV Studio can read these changes. The radio stages each edit so it can finish an interrupted save on startup. Power-cut recovery has been tested in emulation.

## Sound and battery

**Sound** in Settings sets the audio level, FM and AM listening profiles and a noise gate that mutes hiss between words. **Battery** (M 7) adds a receive battery saver and auto off: the screen and receiver sleep after the chosen time, and the first key only wakes the radio.

## Switch between stations

Press **✱** to open Channels on your current saved station. The number beside the title belongs to the highlighted channel. Press **✱** again to show your last eight saved stations with the previous one selected. **M** tunes, the arrows browse and **✱** cycles through Favorites and back to All. Empty lists are skipped.

Press the upper side key on a highlighted channel to pin it. A star beside the title marks a favorite. Press the same key to unpin it. You can pin up to 16 stations. Saved pins return after a restart if the bank, channel numbers and frequencies still match. In the browser, use **S**.

Recent clears when the radio restarts. Browsing and scanning through a station do not add it. Keep a saved station with **M** to include it. Manually entered frequencies are separate.

## Tune by number

Enter a frequency in kHz from home. For 145.525 MHz, enter **145525** and press **M**. Use **✱** to erase a digit or **EXIT** to clear the entry. When no digits are showing, the arrows step through frequencies or saved channels.

## Change a value

Scroll to the row you want. Press **M** to edit, adjust with **↑** or **↓**, then press **M** to apply or **EXIT** to cancel. Two-way choices such as filter width switch immediately with **M**. On the squelch row, you can also press **0** through **9** directly.

Backlight runs from 5 seconds to 5 minutes in 5-second steps. Choose Off or Always at the ends. While editing, press **0** for Off, **1** for 10 seconds, **2** for 30 seconds, **3** for a minute, **4** for five minutes or **5** for Always. Scan resume lets you wait for silence, listen for a fixed time or stop at the first signal. In the browser, use Save settings to keep your choices across reloads. The browser simulates the controls and display with sample signals.

## Find activity

In Scan, highlight **Channels** and press **✱**. Use the arrows to choose All, Mix or a numbered list and press **M** to confirm. Press **M** again to start. Try list 01 for VHF or 02 for UHF in the browser.

For a frequency sweep, choose 144–146 MHz, 430–440 MHz or Custom range. Enter the lower limit in kHz, press **M**, then enter the upper limit and press **M**. Start with **M** or edit the range with **✱**.

While scanning, **↑** or **↓** changes direction. **✱** skips a position for this scan only, up to 64 positions. Press **M** to keep the current station or **EXIT** to return to where you started.

## Watch up to four stations

Set A and B using **M 0** to switch between them. Open Channels with **✱** and pin two more stations with the upper side key. Your first two pins become C and D. Open **M 3** and press **M** on Watch to cycle Single, Dual and Full. Full appears when you have a favorite.

The receiver checks one station at a time. It skips duplicate favorite frequencies and stays on a signal until squelch closes. Very short calls can be missed. Use squelch above zero so it can move on. The large frequency stays on your selected side. The lower line identifies a call on C or D. Scan and Spectrum temporarily take over the receiver.

## Carry the radio without changing stations

From home press **M** then **✱** to lock the keypad. Reception continues. To unlock, press **M** then **✱** within 2.5 seconds.

For automatic locking, open **Keys** in Settings and select Auto lock. Press **M**, choose Off or 15 seconds to 10 minutes in 15-second steps and press **M** again. The timer only runs on the idle home screen. Press a number while editing to jump to that many minutes. Zero turns auto lock off. At startup the radio reads its saved settings. Changes are saved automatically.

## Choose side key shortcuts

Open **Keys** in Settings and highlight Upper key or Lower key. Press **M**, choose Scan, Tune, Channels, A/B, Apps, Settings, Lock, Reverse, Sound or Call fav 1, then press **M**. **EXIT** cancels an edit.

**Sound** opens listening controls directly. **Call fav 1** tunes the first pinned channel. With no pins it opens Channels so you can highlight a station and pin it with the upper key. Removing the first pin makes the next favorite the new shortcut. This action only tunes.

These shortcuts apply on the home screen. In Channels the upper key still pins a favorite. The lower key still takes you home from menus. The keypad **F** always opens Tune from home.

## Switch channel banks

Press **M 6** from home or choose Channel bank in Settings. Pick a bank with **1–5** or the arrows. The preview shows its channel count and first station. **EXIT** cancels. Empty and unavailable banks cannot be opened.

Press **M** to open the list. Switching banks clears favorites, priority checks, Recent and Last heard because the same channel number can mean different stations. Full Watch returns to Dual. Both tuning positions keep their frequencies and lose their old channel names. Select a channel and press **M** to tune.

This changes the channel list for this session. Your other settings stay in place. Restarting restores the original bank. In the simulator try bank 2 for River and North.

## Check the battery

Press **M 7**, or open Battery in Settings, to see estimated charge, measured voltage and the capacity configured for your battery. On Home shows, press **M**, choose Icon, Voltage or Percent with the arrows and press **M** to apply. Light on RX switches with **M**. **EXIT** cancels an edit.

Press **✱** on the Battery screen to toggle Light on RX. With a timed backlight, an incoming signal keeps the light on until the call ends and the light timer runs out. Open monitoring does not keep the light awake. Backlight Off takes precedence.

The radio reads the saved display and receive-light preferences on startup. The journal keeps these settings across restarts. The simulator models voltage from the battery slider using the 2200 mAh discharge curve.

## RF log and shortcuts

Press **M** then the **lower side key** to open the RF log. Browse with the arrows, cycle All, RX and TX with **✱**, tune with **M** or leave with **EXIT**. Lab’s Remote tab can export the log to CSV. The log holds up to 32 entries. Only the newest 12 are retained at the next settings save.

Under **M 3 8 M**, rows 5–7 assign home-screen holds for the upper side key, lower side key and M. Hold for about 0.65 seconds. Select Off to keep only taps. Row 8 adjusts LCD contrast.

Use **F ✱ 5 M** to switch between 12.5 and 6.25 kHz receive filters for narrow FM. This leaves transmit bandwidth unchanged.

## Personalize the boot image

1. Open **Radio Lab → Boot image** with a compatible ClearWave build. Connect the radio and choose **Get from radio**. Download the bitmap to keep an exact backup or save a PNG for editing.
2. Enter a callsign or choose a PNG, JPEG, WebP or 1,024-byte radio bitmap. Lab converts it locally to the 128 × 64 monochrome display. Try solid black and white for lettering or dithering for photos. Adjust framing, threshold and inversion while watching the preview.
3. Return the radio to its home screen. Upload the preview, confirm in Lab and press **M on the radio** when prompted. **EXIT** cancels before saving. Keep power connected until Lab reads the image back and confirms the match.
4. Restart to see the image. To restore the original artwork, choose **Factory logo** and upload that preview.

An interrupted save can erase the previous image. ClearWave uses its built-in artwork when a custom image fails validation. Previewing and downloading leave the radio unchanged.
