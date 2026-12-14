# Sources and acknowledgements

ClearWave's original Rust, Python, JavaScript, graphics and documentation are
licensed under Apache-2.0. See LICENSE and NOTICE.

The exception is `tools/chirp-driver/`, ClearWave's own CHIRP driver and its
test image, licensed GPL-3.0-or-later (see its COPYING and README) because it
runs inside CHIRP and is meant for CHIRP upstream. It was written from
ClearWave's sources, not from Fusion's or CHIRP's drivers.

## Board and protocols

- [F4HWN Fusion 7.0.0](https://github.com/armel/uv-k1-k5v3-firmware-custom/tree/f6f34cbc3e10dd688f8348cc7f4300a859064621) by Armel Fauveau, muzkr and contributors provided hardware and storage layout references. Its Apache-2.0 notices credit Dual Tachyon, Egzumer, OneOfEleven and fagci. ClearWave uses independently written startup, drivers, receiver control and storage code. Register positions were checked against PY32F071 headers from Puya and STMicroelectronics (BSD-3-Clause).
- [UV Studio 2.7.0](https://github.com/armel/armel.github.io/tree/94f206c1a929a40d990cbbf100ad222cc17f48d9/uvstudio) by Armel Fauveau (Apache-2.0), with credits to K5Viewer and UVTools2, and the [CHIRP driver](https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/tag/v7.0.0) informed protocol research. The browser and Python clients implement the wire formats independently.
- [GPSD AIVDM](https://gpsd.gitlab.io/gpsd/AIVDM.html) supplied a sample AIS payload for decoder tests. [USCG message layouts](https://www.navcen.uscg.gov/ais-class-a-reports) and [SSTV timing references](https://bruxy.regnet.cz/web/hamradio/EN/a-look-into-sstv-mode/) informed decoder development.

These releases exclude upstream firmware, vendor libraries, third-party radio
drivers, reference checkouts, calibration and device backups. The firmware and
apps use Rust core and compiler support with local workspace crates. Unicorn,
pyelftools and CHIRP (GPL-3.0-or-later, for the driver check) are test tools only. Quansheng is the hardware manufacturer.
ClearWave is an independent project.
