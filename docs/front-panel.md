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
| M 5 | Apps | Type a two-digit code from the table below, or browse with the arrows |
| M 6 | Channel banks | Preview with 1–5 and press M to open. Also in Settings |
| M 7 | Battery | Home readout, light on receive, battery saver, auto off, charge and pack. Also in Settings |
| M 8 | Transmit | Band, power, time limit, legal limits, roger beep and PTT mode. Also in Settings. See [the transmit guide](transmit.md) |
| M 9 | Edit channel | Save the current frequency as a channel, rename, scan list or delete |

Press the upper side key twice to start your last scan. Press it again to return. By default the lower side key acts like **F**. In the simulator, **S** works like the upper side key. PTT follows the same transmit rules as the radio but only shows the screen; nothing is sent.

## Find an app

Press **M 5**. The arrows move through all apps. **✱** jumps to the next group and the upper side key jumps back a group. **M** opens the highlighted app. **EXIT** takes you back to its row.

Know the code? Type both digits from any group. For example, **M 5 1 0** opens Counter. After the first digit, the display previews matching codes. Take as long as you like. **EXIT** cancels the entry.

| Group | Codes |
| --- | --- |
| Radio | **01** Spectrum · **02** FM radio · **03** Last heard · **04** Fox Hunt |
| Decode | **05** CW reader · **06** APRS RX · **07** DTMF reader |
| Tools | **08** Stopwatch · **09** Countdown · **10** Counter · **11** Cable import · **12** Lab link |

**Fox Hunt** plots the last 60 strength readings and tracks the peak. **CW reader** listens for a 700 Hz Morse tone. Set 6–30 words per minute with the arrows. **APRS RX** shows the sender and beginning of a valid 1200-baud packet. **DTMF reader** shows received keypad tones. In all four, **M** pauses or resumes and **✱** resets the reading. The browser has a signal slider for Fox Hunt. Decoding needs receiver audio.

**Cable import** opens a confirmation screen. Opening the app alone never enables writes. This experimental channel import needs a current backup and a separate hardware preflight. It can leave a partly updated channel list if interrupted. The browser cannot connect to a radio from this page.

**Lab link** lets the connected browser step through stations, switch A/B and tune a receive frequency. Open **M 5 12** and press **M** locally to allow control. **EXIT** or 60 seconds without a valid command restores both tuning positions. Disconnecting the cable alone does not immediately cancel the session. Viewing the screen needs no control permission. See [the app guide](apps.md) for scripts and installable apps.

## How settings work

Use **F** and a digit for squelch, **F ✱** for Sound or **F** then the upper side key to change the tuning step. In Settings the upper side key jumps between Display, Radio and System. **M** then the upper side key opens Spectrum directly.

Every settings page works the same way. **↑** and **↓** choose a row, or press its number. Then **M**:

- **switches** a two-way setting such as Screen, Bandwidth, Light on RX or Legal limits,
- **opens the chooser** for anything with more choices. The current value is in the middle, the next one above and the previous one below. **↑** and **↓** move, **M** applies and **EXIT** cancels,
- **opens the page** for rows marked `>`.

The bottom line always says what **M** does on the highlighted row. **EXIT** goes back one page, and **F** goes home. The radio saves settings after two seconds without a key press, once reception is quiet and you have left Spectrum or finished FM seek.

## Edit channels

Press **M 9**. *Save as new channel* stores the current frequency, mode, filter, step and repeater settings in the first free channel, then asks for a name. Type it like a phone keypad: **2** is A, press it again within a second for B, then C. **↑** and **↓** also step through letters, **✱** deletes, **M** saves. *Name*, *Scan list* and *Delete* change the channel you are on. CHIRP and UV Studio can read these changes. The radio stages each edit so it can finish an interrupted save on startup. Power-cut recovery has been tested in emulation.

## Spectrum and Last heard

Open **M 5 01** for Spectrum. **1** cycles through the radio’s current tuning step (Auto), 5, 12.5, 25 and 100 kHz. **2** switches between live levels and the strongest signal seen at each position. Changing either option starts a fresh sweep. Press **✱** to freeze at the strongest position, then **↑↓** to move the cursor. **M** tunes the selection. **EXIT** goes back. The two options are saved after leaving Spectrum.

Open **M 5 03** for up to 32 received signals. **✱** cycles through All, Memory, VFO, Strong (at least five bars) and This boot. **↑↓** selects a call and **M** tunes it. **Previous** marks a call saved before restart, when the exact age is unknown. Press **0** then **M** to clear the list, or **EXIT** to cancel. Clearing removes every entry, including hidden ones. The newest 12 are saved with settings. During unattended listening the radio also saves new activity after 30 minutes when quiet. You can lose recent calls if power goes off before the next save.

## Sound, battery and FM radio

**Sound** in Settings sets the audio level, FM and AM listening profiles and a noise gate that mutes hiss between words. **Battery** (M 7) adds a receive battery saver and auto off: the screen and receiver sleep after the chosen time, and the first key only wakes the radio. **FM radio** opens with **M 5 02**. **↑** and **↓** tune in 0.1 MHz steps, or type the frequency in tenths (1015 for 101.5 MHz) and press **M**. While typing, **∗** deletes one digit and **EXIT** cancels entry.

With no digits showing, **M** saves or removes the current station. **∗** jumps to the next saved station, wrapping at 108 MHz. **Upper side key** seeks upward with the speaker muted. Press **EXIT** during seek to return to the original station. An empty band also returns there after one pass. The simulator has stations at 88.2, 94.6, 101.5 and 106.0 MHz.

## Switch between stations

Press **✱** to open Channels on your current saved station. The number beside the title belongs to the highlighted channel. Press **✱** again to show your last eight saved stations with the previous one selected. **M** tunes, the arrows browse and **✱** cycles through Favorites and back to All. Empty lists are skipped.

Press the upper side key on a highlighted channel to pin it. A star beside the title marks a favorite. Press the same key to unpin it. You can pin up to 16 stations until power off. In the browser, use **S**.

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

## Put your favorite tools on the side keys

Open **Keys** in Settings and highlight Upper key or Lower key. Press **M**, choose Scan, Tune, Channels, A/B, Spectrum, Last heard, Lock or Reverse, then press **M**. **EXIT** cancels an edit.

These shortcuts apply on the home screen. In Channels the upper key still pins a favorite. The lower key still takes you home from menus. The keypad **F** always opens Tune from home.

## Switch channel banks

Press **M 6** from home. Pick a bank with **1–5** or the arrows. The preview shows its channel count and first station. **EXIT** cancels. Empty and unavailable banks cannot be opened.

Press **M** to open the list. Switching banks clears favorites, priority checks, Recent and Last heard because the same channel number can mean different stations. Full Watch returns to Dual. Both tuning positions keep their frequencies and lose their old channel names. Select a channel and press **M** to tune.

This changes the channel list for this session. Your other settings stay in place. Restarting restores the original bank. In the simulator try bank 2 for River and North.

## Check the battery

Press **M 7**, or open Battery in Settings, to see estimated charge, measured voltage and the capacity configured for your battery. On Home shows, press **M**, choose Icon, Voltage or Percent with the arrows and press **M** to apply. Light on RX switches with **M**. **EXIT** cancels an edit.

Press **✱** on the Battery screen to toggle Light on RX. With a timed backlight, an incoming signal keeps the light on until the call ends and the light timer runs out. Open monitoring does not keep the light awake. Backlight Off takes precedence.

The radio reads the saved display and receive-light preferences on startup. The journal keeps these settings across restarts. The simulator models voltage from the battery slider using the 2200 mAh discharge curve.
