# Plan: getting the driver into CHIRP

Nothing below has been submitted. Every outward step (opening a CHIRP issue, forking, pushing, opening the pull request) needs the owner's approval first.

## Why upstream

Once CHIRP ships the driver, owners pick **Quansheng → UV-K5 V3 ClearWave** in any CHIRP build, with no developer mode, no **Load module** and no Fusion driver. Until then the driver is loaded by hand (see [the CHIRP guide](../../docs/chirp.md)).

## CHIRP's requirements and where we stand

From CHIRP's `.github/pull_request_template.md`, `tools/check_commit.sh` and `tox.ini` at `bc80191` (2026-12-13):

| Requirement | Status |
| --- | --- |
| Pull request against `kk7ds/chirp` master, rebased, no merge commits | To do |
| Files GPLv3; no other licence wording in added lines | Done: GPL-3.0-or-later header, no SPDX tag |
| Test image in `tests/images/` for a new driver | Done: `Quansheng_UV-K5_V3_ClearWave.img` (synthetic, from the emulator) |
| `MemoryMapBytes`, no `six`/`future`, no `print`, `eval`, `subprocess` or GUI imports | Done |
| Translated strings must be literals; locale build must not change | Done: the driver uses no `_()` |
| Under 51% word overlap with any existing driver | Done: at most 26% |
| `tools/cpep8.py` (flake8, 79 columns) | Passes |
| `tests/test_drivers.py` with the image | Passes (35 passed, 9 skipped, strict bitwise clean) |
| Commit subject under 99 characters, blank second line, `Fixes #NNNN` for a new model | To do, after the issue exists |
| Optional: listed in `tests/driver_setting_docs.yaml` with `set_doc()` on every setting | Not done; worth adding before submission |

## Steps

1. **Verify on hardware.** On one authorized radio, with the full preflight in [HARDWARE_SAFETY.md](../../HARDWARE_SAFETY.md), download with the CHIRP desktop GUI, upload a small change and download again. Also run `tools/radio_check.py`. CHIRP reviewers expect a driver that has worked on a real radio, and so does this project. That upload is a physical write and needs its own authorization.
2. **Freeze the identity.** The driver accepts only `ClearWave n1`. Before submitting, record in `docs/chirp.md` that the logical map behind `n1` will not change. Any layout change gets a new identity (`n2`) and a driver update in CHIRP.
3. **Open a CHIRP issue** for the new model ("Quansheng UV-K5 V3 with ClearWave firmware"), linking the ClearWave repository and this directory.
4. **Prepare the pull request** on a fork of `kk7ds/chirp`, in one commit:
   - `chirp/drivers/uvk5_clearwave.py` (this file, unchanged)
   - `tests/images/Quansheng_UV-K5_V3_ClearWave.img`
   - Commit subject `uvk5_clearwave: Add Quansheng UV-K5 V3 ClearWave`, a blank line, a short body and `Fixes #NNNN`.
   Run `tox -e style,driver -- -k ClearWave` and `tools/check_commit.sh origin/master` there first.
5. **Review and maintenance.** Answer review on the pull request and keep this directory as the source of truth. Changes made upstream come back here, and our changes go upstream as follow-up pull requests. CHIRP's daily build ships the driver after merging.
6. **After the merge**, update `docs/chirp.md` to drop the **Load module** steps. Point `tools/clearwave_chirp.py` at CHIRP's built-in driver, so it needs neither Fusion's driver nor a download.

## Risks

- CHIRP may ask why a firmware variant needs its own model rather than a variant of their `uvk5.py`. The reasons: a different identity, a different channel count (1024), no calibration in the map, and a radio that refuses transmit settings from a cable.
- Reviewers may question the fixed `ClearWave n1` identity. The driver refuses anything else on purpose, so a future map change cannot be written with an old driver.
- CHIRP's model list sorts by model then variant, so the radio appears as **UV-K5 V3 ClearWave** next to the other UV-K5 entries.
