# Connect a radio

**If cable use triggered transmission, keep that radio off and stop live backup attempts.** Use only a verified current backup from that exact unit. The cable can trigger the transmit contact before any data arrives.

[Radio Lab](https://i12bp8.github.io/clearwave-site/lab/) has four tabs. Remote mirrors the radio. Apps lists packages and space on the device. Create runs scripts locally. Firmware shows the beta version and checksums.

## Before you connect

You need a desktop computer with Chrome or Edge, a compatible programming cable, a charged battery and a way to restore your original firmware. If any of these checks are unfamiliar, [try the simulator](https://i12bp8.github.io/clearwave-site/) first.

**First setup clears your channels and settings.** A backup contains radio data, not a copy of the running firmware. Keep the backup private and keep a separate matching recovery image.

## Install the base firmware

**Start in Firmware.** Remote needs a radio running ClearWave. You can browse apps and use the simulator while you check compatibility.

1. Verify the board, processor, storage layout and original bootloader (7.00.07) independently. The intended target is the **UV-K5(8) V3 with a PY32F071**. A model name or USB cable alone cannot confirm a match. If in doubt, stay in the simulator.
2. Read the [release notes](https://github.com/i12bp8/clearwave-firmware/releases/tag/v0.1.0-beta.12) and [hardware checklist](https://github.com/i12bp8/clearwave-firmware/blob/main/HARDWARE_SAFETY.md). Hardware testing is limited. A failed install can leave your radio unusable.
3. Use receive-only operation and turn off voice activation (VOX) before connecting. Before any write, verify recovery with the original bootloader and a known-good matching recovery image. Keep two independent backups from this unit and compare calibration. A saved configuration alone cannot restore firmware.
4. Open [Firmware](https://i12bp8.github.io/clearwave-site/lab/#firmware) in a desktop browser with Web Serial. Read and download a backup or supply a verified earlier backup for this exact radio. If you cannot do either, stop.
   Download your backup before continuing. Save the separate calibration file too. Calibration contains the factory adjustments for this particular radio.
5. Review the model, build, power and backup checks. Receive only is the default. Keep the cable and power stable. If installation fails, stop and record the error before taking any recovery action.

After a successful install, restart normally. Leave programming mode before using Remote.

## First start

At **Welcome**, pressing **M** will erase the old channels, settings, apps, voice prompts and logs and set up PMR446 channels 1–16 in scan list 1 (narrow FM, on PMR 1, dual watch off). The factory calibration is never erased. Until you press M the radio receives but saves nothing; **EXIT** asks again at the next start. Keep the radio on during setup. If it is interrupted, it asks again at the next start.

## Connect to Radio Lab

1. Close other serial tools and connect the programming cable. Power on normally.
2. Select **Already on ClearWave → Connect radio**. Choose the cable in the browser. The mirror starts once Lab receives a complete screen.
3. Use **Remote** to press any key on the radio from the browser, or tune directly. No setting on the radio is needed. PTT is never available remotely. Lab asks before each local test install. The Transmit page and channel import approval require the radio’s own keys.

Once you see the live display, [add FM Radio](install-apps.md).

Refreshing the same tab reopens a single matching authorized cable when the browser permits it. Use **Disconnect** to stop reconnecting. Refresh never resumes an installation. Keep the tab open during transfers.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No cable picker | Use desktop Chrome or Edge over HTTPS and check site permissions. |
| Port busy | Close other Lab tabs and channel editors. Check the plug is fully seated. |
| Update mode detected | Power off and restart normally for Remote. |
| Install button disabled | Check that the display is live, the radio reports app storage and the title fits. At capacity only updates are available. |
| Preview changes while the radio stays still | Create uses a local display and simulated signal. Return to Remote for the physical screen. |

The browser handles the connection and backups locally. Keep backups private. When [reporting an issue](https://github.com/i12bp8/clearwave-site/issues), include the browser, firmware version and exact steps. Leave out personal channels, calibration files and serial numbers.
