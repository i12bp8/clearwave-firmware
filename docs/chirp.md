# Program the radio with CHIRP

ClearWave keeps Fusion 7's memory layout, so CHIRP works with the same driver Fusion users already have. You need no app on the radio.

## Set up CHIRP

1. Install [CHIRP](https://chirpmyradio.com/) (a recent "next" build).
2. Download `f4hwn.chirp.v7.0.0.py` from the [Fusion 7.0.0 release](https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/tag/v7.0.0).
3. In CHIRP, open **Help → Developer mode**, restart CHIRP, then **File → Load module** and pick the driver file. Load it again after each CHIRP restart.
4. Connect the programming cable and turn the radio on normally.

## Download

Choose **Radio → Download from radio**, your cable's port, vendor **Quansheng** and model **UV-K1 & UV-K5 V3 (F4HWN)**. The radio needs no key press. The firmware shows as *ClearWave n1*.

## Upload

1. Edit channels and settings, then choose **Radio → Upload to radio**.
2. The radio shows **Allow CHIRP upload?** Press **M** within five seconds. **EXIT** refuses, and nothing changes. If you were too slow, start the upload again in CHIRP.
3. The radio writes the channels and settings, shows **Import complete** and restarts.

Upload a file you downloaded from this radio. A file from another radio replaces this radio's channels, names and lists in the active bank. Keep the backup you made before installing ClearWave.

**If an upload stops halfway**, the blocks before the error are already written. The radio shows *Import stopped*. Restart it, download again and check your channels before you use them.

## What CHIRP changes

| In CHIRP | On ClearWave |
| --- | --- |
| Channels: frequency, name, mode, bandwidth, step, offset, tones, power, busy lock, scan lists | Used directly |
| Scan list names | Used directly |
| VFO A and B frequencies | Used after the restart |
| Squelch (Sql) | Squelch |
| Dual watch (TDR) | Watch: Single or Dual (Full watch is set on the radio) |
| Backlight time (BackLt) | Backlight |
| Maximum backlight level (BLMax) | Brightness |
| Battery saver (BatSav) | Battery saver (1:5 becomes Max) |
| Auto off (SetOff) | Auto off, rounded down to 1, 5, 10, 30, 60 or 120 minutes |
| Scan resume (ScnRev) | Immediate resume appears as 0.25 seconds, the shortest Fusion delay. Uploading it unchanged keeps Immediate. To change Immediate to exactly 0.25 seconds, use the radio. |
| Auto keypad lock | Auto lock |
| Battery type (BatTyp) | Pack |
| Battery text (BatTxt) | Home readout: icon, voltage or percent |
| Backlight on RX | Light on RX |
| Invert display (SetInv) | Screen inverted |
| Scan speed (SetScn) | Scan speed |
| FM and AM RX profiles (SetAud) | Sound profiles |

**Transmit settings are set on the radio only.** CHIRP shows Fusion's F Lock, power (SetPwr), time-out (TxTOut, SetTot) and PTT mode fields, but ClearWave ignores changes to them. Use **M 8** on the radio. This keeps band unlocks and power changes in the owner's hands.

ClearWave also applies LCD contrast and the narrow FM receive filter. Other Fusion settings (fonts, key beeps, DTMF, menu layout and so on) are stored unchanged for a later return to Fusion. They have no effect on ClearWave.

## Not supported

- Stock Quansheng memory layout. Radios set up by ClearWave's welcome screen use Fusion's layout and work.
- Uploading calibration. Leave **Upload calibration** off. The radio refuses those blocks.
- Switching banks from CHIRP. CHIRP edits the bank that was active when the radio started.

## Tested

`tools/check_chirp.py` runs the driver's own serial functions, unmodified, against ClearWave in the ARM emulator. It downloads, checks that a refused upload changes nothing, uploads with a simulated M press and downloads again after the restart. The complete logical download and duplicate calibration reads were checked on a connected receive-only radio using the backup client. Physical uploads and the desktop GUI remain unverified. Use `tools/radio_check.py` with a real radio to confirm reads.
