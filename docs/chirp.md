# Program the radio with CHIRP

ClearWave has its own CHIRP driver, [`tools/chirp-driver/uvk5_clearwave.py`](../tools/chirp-driver/README.md). It talks only to ClearWave, shows only the settings ClearWave uses and never touches calibration. ClearWave also keeps Fusion 7's memory layout, so Fusion's driver works as well. You need no app on the radio.

## Set up CHIRP

1. Install [CHIRP](https://chirpmyradio.com/) (a recent "next" build).
2. Download `uvk5_clearwave.py` from this repository's `tools/chirp-driver` folder.
3. In CHIRP, open **Help → Developer mode**, restart CHIRP, then **File → Load module** and pick the driver file. Load it again after each CHIRP restart.
4. Connect the programming cable and turn the radio on normally.

The driver has not been submitted to CHIRP yet ([plan](../tools/chirp-driver/UPSTREAMING.md)). Once CHIRP ships it, steps 2 and 3 go away.

**With Fusion's driver instead:** load `f4hwn.chirp.v7.0.0.py` from the [Fusion 7.0.0 release](https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/tag/v7.0.0) the same way and choose model **UV-K1 & UV-K5 V3 (F4HWN)**. It shows Fusion's transmit settings, which ClearWave ignores, leaves calibration upload to you to keep off, gives up on the first lost block and leaves new channels in empty rows marked as not scannable. Images from the two drivers do not open in each other.

## Download

Choose **Radio → Download from radio**, your cable's port, vendor **Quansheng** and model **UV-K5 V3 ClearWave**. The radio needs no key press. CHIRP reports the firmware as *ClearWave n1*. The driver refuses a radio that answers with anything else, such as Fusion, stock firmware or a ClearWave radio that has not finished its welcome setup.

## Upload

1. Edit channels and settings, then choose **Radio → Upload to radio**.
2. The driver first reads the radio's channels and refuses, before writing anything, an image that would clear a channel's TX lock or holds a frequency the radio cannot use.
3. The radio shows **Cable import** while the blocks arrive. No key press is needed.
4. The radio shows **Import complete** and restarts.

Upload a file you downloaded from this radio. A file from another radio replaces this radio's channels, names and lists in the active bank. Keep the backup you made before installing ClearWave.

**Lost blocks.** On a real radio the programming cable occasionally drops a block; the radio keeps showing *Ready for CHIRP* and waits for it. ClearWave's driver sends such a block again, up to four times. Fusion's driver gives up at the first one.

**If an upload stops halfway**, the blocks before the error are already written. The radio shows *Import stopped*. Restart it, download again and check your channels before you use them.

## From the command line

`tools/clearwave_chirp.py` does the same without the CHIRP window. It needs CHIRP installed, since it uses CHIRP as a library. It finds the cable on its own. It uses ClearWave's driver: from a checkout it loads `tools/chirp-driver/uvk5_clearwave.py`; run on its own it downloads a pinned copy from GitHub, checks its SHA-256 and keeps it in `~/.cache/clearwave`. You don't need developer mode or **Load module**.

```sh
tools/clearwave_chirp.py import channels.csv    # add or replace channels, then upload
tools/clearwave_chirp.py import channels.csv --scan-list 2 --list-name AIR
tools/clearwave_chirp.py import channels.csv --dry-run
tools/clearwave_chirp.py export channels.csv    # the radio's channels as a CHIRP CSV
tools/clearwave_chirp.py download radio.img     # opens in CHIRP desktop
tools/clearwave_chirp.py upload radio.img
```

`import` reads the radio, sets only the channels the CSV lists (by its **Location** column) and uploads. It saves the radio's previous contents as `<csv name>-radio-before-<time>.img` next to the CSV, so you can go back with `upload`. Channels between 108 and 137 MHz get the channel's TX lock, so airband channels stay receive-only. The CSV format is CHIRP's own: export one from CHIRP or from `export`. `--scan-list N` (1–24) puts the imported channels in that list, and `--list-name` names the list (up to three letters).

## What CHIRP changes

| In CHIRP (ClearWave driver) | On ClearWave |
| --- | --- |
| Channels 1–1024: frequency, name, mode (FM, NFM, AM, NAM, USB), step, shift and offset, tones and DCS, power, skip | Used directly. A blank power uses the radio's power setting. |
| Channel extras: scan list, busy channel lockout, reverse | Used directly |
| Channel extra: TX lock | Shown, not editable. See below. |
| Squelch, Watch (Single or Dual) | Squelch, watch (Full watch is set on the radio) |
| FM and AM sound profiles, Narrow FM receive filter | Sound profiles, narrow filter |
| Auto keypad lock | Auto lock |
| Backlight time, Brightness, Backlight on receive | Backlight, brightness, light on RX |
| Inverted screen, LCD contrast | Screen inverted, contrast |
| Scan resume, Scan speed | Scan resume and speed. *Carrier + 0.25 s* also stands for Immediate: uploading it unchanged keeps Immediate. To change Immediate to exactly 0.25 seconds, use the radio. |
| Battery saver, Auto off, Battery pack, Home battery readout | Battery saver, auto off (1, 5, 10, 30, 60 or 120 minutes), pack, readout |
| Scan list names (3 characters) | Used directly |

**The driver sets the TX lock on airband channels.** Every channel between 108 and 137 MHz, every new channel and every channel whose transmit frequency, shift or offset changes is saved with its TX lock on, so it obeys the radio's band plan. A channel you unlocked on the radio stays unlocked while its transmit frequency is unchanged. The radio itself refuses to clear a lock from a cable.

**Transmit settings are set on the radio only.** The driver does not show F Lock, power (SetPwr), time-out or PTT mode, and their bytes go back unchanged. ClearWave would ignore them anyway. Use **M 8** on the radio. This keeps band unlocks and power changes in the owner's hands. With Fusion's driver these fields appear but have no effect.

Other Fusion settings (fonts, key beeps, DTMF, menu layout, VFO records and so on) are not shown and are stored unchanged for a later return to Fusion.

## Not supported

- Stock Quansheng memory layout. Radios set up by ClearWave's welcome screen use Fusion's layout and work.
- Uploading calibration. ClearWave's driver cannot read or write it. With Fusion's driver, leave **Upload calibration** off; the radio refuses those blocks.
- Switching banks from CHIRP. CHIRP edits the bank that was active when the radio started.

## Tested

`tools/check_chirp_driver.py` runs ClearWave's driver inside real CHIRP against ClearWave in the ARM emulator. It downloads, edits channels and settings through the driver, uploads without a key press (including an airband channel and a cross-DCS repeater in empty slots), downloads again after the restart and confirms that the transmit bytes and calibration did not change. It also checks that other firmware is refused after the hello, that an image clearing a TX lock is refused before the first write, and that a failed final save reports an error. CHIRP's own driver test suite passes with the driver and its test image ([details](../tools/chirp-driver/README.md#tests)).

`tools/check_chirp.py` runs Fusion's driver's serial functions, unmodified, against the same emulator.

The complete logical download and duplicate calibration reads were checked on a connected receive-only radio using the backup client. On a physical radio, beta.13 uploads failed: new channels in empty slots were refused (*Import stopped*), because an erased slot reads as a TX-locked record, and the M prompt did not always appear. This build fixes the first and removes the prompt. Physical uploads, ClearWave's driver on a physical radio and the desktop GUI remain unverified. Use `tools/radio_check.py` with a real radio to confirm reads.
