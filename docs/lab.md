# Connect a radio

[Radio Lab](https://i12bp8.github.io/clearwave-site/lab/) has four tabs. Remote mirrors the radio. Apps lists packages and space on the device. Create runs scripts locally. Firmware shows the beta version and checksums.

## I have stock or custom firmware

**Start in Firmware.** Remote needs a radio running ClearWave. You can browse apps and use the simulator while you check compatibility.

1. Verify the board, MCU, storage layout and original bootloader independently. The intended target is the **UV-K5(8) V3 with a PY32F071**. A model name or USB cable alone cannot confirm a match. If in doubt, stay in the simulator.
2. Read the [release notes](https://github.com/i12bp8/clearwave-firmware/releases) and [hardware checklist](https://github.com/i12bp8/clearwave-firmware/blob/main/HARDWARE_SAFETY.md). This beta has passed software tests only. A failed install can leave your radio unusable.
3. Before any write, verify recovery with the original bootloader and a known-good matching recovery image. Keep two independent backups from this unit and compare calibration. A saved configuration alone cannot restore firmware.
4. Open [Firmware](https://i12bp8.github.io/clearwave-site/lab/#firmware) in a desktop browser with Web Serial. Read and download a backup or supply a verified earlier backup for this exact radio. If you cannot do either, stop.
5. Review the model, build, power and backup checks. Receive only is the default. Keep the cable and power stable. If installation fails, stop and record the error before taking any recovery action.

After a successful install, restart normally. Leave programming mode before using Remote.

## I already have ClearWave

1. Close other serial tools and connect the programming cable. Power on normally.
2. Select **Already on ClearWave → Connect radio**. Choose the cable in the browser. The mirror starts once Lab receives a complete screen.
3. Use **Remote** to press any key on the radio from the browser, or tune directly. No setting on the radio is needed. PTT is never available remotely. Approving an app install, the Transmit settings page and cable import respond only to the radio's own keys.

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
