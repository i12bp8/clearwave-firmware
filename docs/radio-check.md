# Check a radio over the cable

`tools/radio_check.py` connects through the programming cable and walks you through a checklist on a radio running ClearWave. It needs a build with the status report such as the development images `target/clearwave-native.bin` and `target/clearwave-native-tx.bin` built from this tree.

```sh
python3 tools/radio_check.py /dev/ttyUSB0           # guided checklist
python3 tools/radio_check.py /dev/ttyUSB0 --watch   # live status line
python3 tools/radio_check.py /dev/ttyUSB0 --watch --json
```

**The tool only listens.** It sends the normal-mode identity (`0x0514`), bounded logical reads (`0x051B`, the reads CHIRP and the backup tool use) and the status report (`0x7C1A`). It refuses to build any other request, so it cannot write flash, press keys, tune or transmit. You operate the radio, and the tool watches the result.

| Step | What you do | What the tool checks |
| --- | --- | --- |
| Connect | Turn the radio on | Identity, flash storage, battery voltage, CHIRP-style reads of channel 1 and two matching calibration reads |
| Keypad | Press every key once | Each of the 17 keys reaches the firmware. On the receive-only build, also PTT |
| Receive | Tune to a quiet frequency, then an active one | Squelch stays closed on noise and opens on a signal, RSSI rises, you confirm audio, a CTCSS or DCS tone is reported |
| Settings | Change squelch, wait, power cycle | The new value survives a restart (the settings journal on real flash) |
| Scan | Start a scan with M 4 | The scanner moves across frequencies and stops on a signal |
| Transmit | Only with `--transmit`, a dummy load and a legal frequency | You key up yourself while the tool is silent (the radio refuses PTT during cable traffic). The tool checks the radio returns to receive with the transmitter off |

The report is saved to `backups/radio-check/`, which Git ignores because it describes your radio.

## Status report (0x7C1A → 0x7C9A)

The request has no payload. The reply is 48 bytes, format 1. The firmware reads RAM state and chip registers only. It changes nothing.

| Bytes | Field |
| --- | --- |
| 0 | Format (1) |
| 1 | Flags: transmit build, audio open, receiver on, storage OK, keypad locked, PTT down, stock layout, tone heard (bits 0–7) |
| 2 | Storage status: 0 OK, 1 I/O error, 2 corrupt, 3 no flash |
| 3 | Active side (0 A, 1 B) |
| 4–7 | Frequency in 10 Hz units |
| 8–11 | Mode (FM, AM, USB), narrow, squelch level, signal bars |
| 12–17 | BK4829 RSSI (0x67), noise (0x65) and glitch (0x63) |
| 18–22 | Battery ADC, voltage in 10 mV, percent |
| 23 | Active channel bank |
| 24–27 | Milliseconds since start |
| 28–30 | Key held, last key pressed, press counter (remote-key numbering, 18 is PTT, 255 none) |
| 31 | Screen |
| 32–43 | BK4829 registers 0x30, 0x33, 0x37, 0x43, 0x47 and 0x3F |
| 44 | Battery type |
| 45–46 | Channel index, big-endian, 0xFFFF for a frequency |
