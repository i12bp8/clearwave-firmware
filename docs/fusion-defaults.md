# ClearWave and the Fusion 7.0.0 preset

Compared on 14 December 2026 against [Fusion source f6f34cb](https://github.com/armel/uv-k1-k5v3-firmware-custom/tree/f6f34cbc3e10dd688f8348cc7f4300a859064621), its [keypad guide](https://github.com/armel/uv-k1-k5v3-firmware-custom/blob/v7.0.0/README.md) and [release inventory](https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/tag/v7.0.0). The Fusion preset is separate from Service and the 49 downloadable overlays. This is a software comparison of this working tree. A mapped control does not establish hardware equivalence.

## All 80 menu entries

With the pinned Fusion checkout in `.reference/fusion`, its Fusion build database and Arm GNU 13.3.rel1 available, run `python3 tools/audit_fusion_menu.py`. It preprocesses the release menu with its actual build definitions and compares the flat menu, category membership and identifiers below. The check covers inventory only.

| Group | Count | Fusion identifiers | ClearWave controls and gaps |
| --- | ---: | --- | --- |
| Channels | 21 | `STEP, TXP, SET_PWR, R_DCS, R_CTCS, T_DCS, T_CTCS, SFT_D, OFFSET, W_N, SET_NFM, BCL, COMPAND, AM, TX_LOCK, PTT_ID, LIST_CH, MEM_CH, DEL_CH, MEM_NAME, SET_CFG` | Use ✱ for memories, F for step, filter and mode, M 9 for save, naming, list and delete, M 6 for bank preview and selection. CHIRP handles offset, tones, busy lock and per-channel power. Bank selection lasts a session. F ✱ 5 M selects the narrow FM receive filter. Compander, PTT ID and a complete on-radio repeater editor remain open. |
| Scan | 6 | `S_LIST, S_PRI, S_PRI_CH_1, S_PRI_CH_2, SC_REV, SET_SCN` | M 4 groups channel and range scans. M 3 5 M sets resume and M 3 6 M toggles speed. First and second favorites supply priority. List 25 uses the imported mix mask. ClearWave asks before resuming a saved scan. |
| Keys | 10 | `F1SHRT, F1LONG, F2SHRT, F2LONG, MLONG, AUTOLK, SET_LCK, SET_KEY, SET_PTT, 1_CALL` | M 3 8 M assigns taps, holds and auto lock. Call uses the first favorite. M ✱ locks or unlocks. M 8 offers PTT modes on TX builds. Configurable lock policy and the complete action picker remain open. |
| Power | 4 | `SAVE, BAT_TXT, SET_OFF, SET_SAV` | M 7 provides saver, readout, receive lighting and auto off. Saver choices differ. Bench current and sleep measurements are outstanding. |
| Display | 12 | `MDF, PONMSG, ABR, ABR_MIN, ABR_MAX, ABR_ON_TX_RX, SET_CTR, SET_INV, SET_MET, SET_GUI, VOL, SET_FNT` | M 3 controls inversion, brightness, timeout and watch layout. The scan meter appears on a received signal. Keys row 8 adjusts contrast. Lab can save and restore boot images. Separate brightness floor, font and layout selectors, alternate meter, adjustable boot greeting, TX lighting and manual light overrides remain open. |
| Timers | 4 | `TOT, SET_TOT, SET_EOT, SET_TMR` | Transmit time limit available on TX builds. Alert patterns and simultaneous RX and TX time displays remain open. |
| Audio | 6 | `MIC, MIC_BAR, BEEP, SET_VOL, SET_AUD, SET_RXG` | F ✱ adjusts listening level, five FM profiles, three AM profiles and a noise gate. Microphone gain and bar, key beeps and complete RF gain selection remain open. |
| Radio | 6 | `SQL, STE, RP_STE, ROGER, VOX, TDR` | F and a number set squelch. M 3 selects Single, Dual or Full watch. TX builds provide VOX and roger. Tail elimination controls remain open. |
| Dtmf | 5 | `UPCODE, DWCODE, D_ST, D_PRE, D_LIVE_DEC` | No built-in editor for the two DTMF sequences, sidetone, preload or live decoding. An optional decoder does not cover the built-in workflow. |
| Service | 6 | `F_LOCK, 350EN, BATCAL, BATTYP, SET_NAV, RESET` | M 8 provides band profiles in TX builds. M 7 shows battery information. Calibration stays read-only. Independent 350 MHz switch, keypad layout choice and full reset menu remain open. |

## Defaults and navigation

Fusion's [settings loader](https://github.com/armel/uv-k1-k5v3-firmware-custom/blob/v7.0.0/App/settings.c) uses fallback values when saved fields are invalid. Examples include squelch 1, brightness ceiling 10, backlight code 12 (60 seconds), scan resume code 14 (3.5 seconds), auto lock off, Monitor on side 1 and Scan on side 2. A valid configuration takes precedence. ClearWave starts with Scan and Tune as the two shortcuts. Its [keypad guide](front-panel.md) groups less frequent options by task. No migration replaces user settings with Fusion defaults.

## Outside the menu

- **Scanning** uses named lists, All, Mix, temporary exclusions, priority, frequency ranges and resume. See [scan controls](scanning.md). Verify weak and fading signals, tone acquisition and actual sweep rates side by side before comparing speed.
- **Reception** includes FM, AM and USB with factory squelch thresholds. Compare intelligibility, noise floor, clipping, sensitivity and speaker level on matched hardware. A strong meter reading alone does not establish intelligible audio.
- **Storage and desktop tools** include [CHIRP](chirp.md), a serial screen viewer, remote controls and five bank previews. Test real CHIRP uploads, UV Studio reconnect, screenshots and bank changes separately. Fusion multiboot, firmware switching, BEAM, AirCopy, QR exchange and rescue tools lack verified equivalents.
- **Built-in tools** still differ. Broadcast FM and Spectrum remain installable through Lab by design. M then the lower side key opens the RF log. Lab exports the current history to CSV. Audio scope, Fox Hunt, Morse beacon and flashlight controls still lack verified built-in equivalents.
- **Hardware gates** include display readability and key timing, battery calibration, power consumption, receiver performance and conducted TX tests. Follow [hardware safety](../HARDWARE_SAFETY.md). Do not infer measured RF performance from emulation.

## Compiled switches

The Fusion release compilation of `App/ui/menu.c` defines the following 57 feature switches. Some describe implementation choices, shared code or hardware support. Presence alone does not mean a feature is switched on after startup. For example, support for VOX is distinct from a saved VOX setting. The menu audit checks this list against the compilation database.

<details>
<summary>Show all 57 switches</summary>

`ENABLE_AUDIO_BAR`
`ENABLE_BIG_FREQ`
`ENABLE_COPY_CHAN_TO_VFO`
`ENABLE_CUSTOM_MENU_LAYOUT`
`ENABLE_FASTER_CHANNEL_SCAN`
`ENABLE_FEAT_F4HWN`
`ENABLE_FEAT_F4HWN_ACTION_PICKER`
`ENABLE_FEAT_F4HWN_AUDIO`
`ENABLE_FEAT_F4HWN_AUDIO_SCOPE`
`ENABLE_FEAT_F4HWN_CA`
`ENABLE_FEAT_F4HWN_CTR`
`ENABLE_FEAT_F4HWN_FULL_WATCH`
`ENABLE_FEAT_F4HWN_FW_ASSETS`
`ENABLE_FEAT_F4HWN_GMRS_FRS_MURS`
`ENABLE_FEAT_F4HWN_INV`
`ENABLE_FEAT_F4HWN_K5VIEWER`
`ENABLE_FEAT_F4HWN_LOGO`
`ENABLE_FEAT_F4HWN_LOGO_SAV`
`ENABLE_FEAT_F4HWN_MEM`
`ENABLE_FEAT_F4HWN_MENU_CAT`
`ENABLE_FEAT_F4HWN_MULTIBOOT`
`ENABLE_FEAT_F4HWN_MULTIBOOT_HOT_CFG`
`ENABLE_FEAT_F4HWN_MULTIBOOT_OVERLAY`
`ENABLE_FEAT_F4HWN_NARROWER`
`ENABLE_FEAT_F4HWN_OVERLAY_APPS`
`ENABLE_FEAT_F4HWN_OVERLAY_BEAM`
`ENABLE_FEAT_F4HWN_OVERLAY_INFO`
`ENABLE_FEAT_F4HWN_PMR`
`ENABLE_FEAT_F4HWN_QRCODE`
`ENABLE_FEAT_F4HWN_RESCUE_OPS`
`ENABLE_FEAT_F4HWN_RESET_VFO`
`ENABLE_FEAT_F4HWN_RESUME_STATE`
`ENABLE_FEAT_F4HWN_RXTX_LOG`
`ENABLE_FEAT_F4HWN_RXTX_LOG_K5VIEWER`
`ENABLE_FEAT_F4HWN_RX_TX_TIMER`
`ENABLE_FEAT_F4HWN_SCAN_FASTER`
`ENABLE_FEAT_F4HWN_SCAN_PROGRESS`
`ENABLE_FEAT_F4HWN_SCAN_RSSI`
`ENABLE_FEAT_F4HWN_SCAN_SUBAUDIBLE`
`ENABLE_FEAT_F4HWN_SET_FNT`
`ENABLE_FEAT_F4HWN_SLEEP`
`ENABLE_FEAT_F4HWN_SPECTRUM`
`ENABLE_FEAT_F4HWN_VOL`
`ENABLE_FLASHLIGHT`
`ENABLE_FMRADIO`
`ENABLE_KEEP_MEM_NAME`
`ENABLE_RSSI_BAR`
`ENABLE_SCAN_RANGES`
`ENABLE_SMALL_BOLD`
`ENABLE_SPECTRUM`
`ENABLE_SQUELCH_MORE_SENSITIVE`
`ENABLE_SWD`
`ENABLE_TX1750`
`ENABLE_UART`
`ENABLE_USB`
`ENABLE_VOX`
`ENABLE_WIDE_RX`

</details>
