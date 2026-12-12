# Contributing to ClearWave

Try the [simulator](https://i12bp8.github.io/clearwave-site/) and open an issue
with the release version, key sequence, expected screen and actual result.
Keep private radio data and backups off GitHub.

For a firmware change, include a regression test, run the checks in the README
and report image size and emulator stack usage. Describe any storage, timing
or RF changes. Follow [hardware safety](HARDWARE_SAFETY.md). Software tests
are enough to submit a patch. Distinguish hardware observations from simulation.

Use the [apps repository](https://github.com/i12bp8/clearwave-apps) for new
installable receivers and the [site repository](https://github.com/i12bp8/clearwave-site)
for the browser interface. Changes to the app ABI or script engine must keep
the firmware and SDK copies in sync. Document provenance and licenses for any
new dependencies, graphics, protocol samples or copied material.
