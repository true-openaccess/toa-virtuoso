# Changelog

## v0.1.0

First public release of `toa-virtuoso`, exporting Cadence Virtuoso schematics and Maestro verification views into [TOA 0.2](https://true-openaccess.github.io/toa/en/spec/0.2/) drafts.

### Commands

- `toa-virtuoso convert` — convert an `rnl-virtuoso` export (0.11.0+ recommended; 0.10.0+ supported) or a directory of RNL 0.4 Spectre netlists (`--netlists --source`) into `ifc` and `ckt` drafts, with device-table `@DEVICE` annotation, element-definition file generation/referencing (`--device-file`, `--write-device-file`), unexported library skipping (`--skip-lib` / `rnl-virtuoso --skip-library`), bus-pin grouping, and RNL package trimming (`--trim-package`).
- `toa-virtuoso maestro` — convert a Maestro view (`maestro.sdb`, `active.state`) and per-test nominal ADE netlists into `tbn` and `tpl` drafts, with ADE calculator-to-Python translation, Verilog-A and alternate-schematic-view (`--other-views`) DUT variants, unexported vendor Verilog-A library handling (`--skip-lib`, `--device-dir`), and Markdown designer reports (`--report`).
- `toa-virtuoso next` — reconcile freshly exported drafts against sealed objects in a library, dropping unchanged drafts, rewriting references to existing object names, and chaining changed drafts as next generations (`base` and `.g<N>`).
- `toa-virtuoso lib` — write a frozen library (`lib`) draft of all drafts and latest-generation objects in a library using `toa`'s readable-name rules (`toa-types`).
- `toa-virtuoso check` — validate drafts and sealed objects in a library against TOA 0.2 rules before sealing.
- Exit codes: `0` done, `1` problems found (including `maestro` when any enabled test fails to export), `2` usage error.

### Supported platforms

Prebuilt release archives (`toa-virtuoso`, `LICENSE`, `README.md`, `README.zh.md`, `CHANGELOG.md`, `THIRD-PARTY-LICENSES.txt`, plus `SHA256SUMS`):

- Linux x86_64 (`x86_64-unknown-linux-musl`, statically linked)
- Linux aarch64 (`aarch64-unknown-linux-musl`, statically linked)
- Windows x86_64 (`x86_64-pc-windows-msvc`, statically linked CRT)
- macOS Apple Silicon (`aarch64-apple-darwin`)
- macOS Intel (`x86_64-apple-darwin`)

### Known issues

- **Embedded analysis runtime triggers new generations on runtime updates:** `maestro` embeds `tb/analyze_runtime.py` verbatim into `analyze/main.py` of each exported testbench (`tbn`). Any change to the analysis runtime changes every re-exported `tbn` and its dependent `tpl`, causing `next` to create a new generation for those objects even when the Virtuoso setup did not change.
- **Unverified calculator functions:** Several translated ADE calculator functions (`db`, `stddev`, `delayMeasure`, `value` with `?period`/`?xName`, `VDC`/`IDC`, and `vfreq`/`ifreq` on `.ac` results) have been tested only on synthetic PSF ASCII files and have not yet been verified against live Spectre/Maestro simulation outputs.
- **Manual Maestro preparation:** `toa-virtuoso` does not invoke Virtuoso and does not ship SKILL automation scripts; copying Maestro/ADE XL views into a temporary library and generating nominal per-test netlists is performed by the user on the Virtuoso host.
- **Unsupported Maestro/ADE features:** Optimization modes, device parameter sweeps (`parameters`/`parametersets`), statistical corners (`statvars`), per-test models (`modeltest`), model groups (`modelgroupname`), per-corner spec overrides, layout-extracted views (e.g. `calibre`), and waveform-only tests with no scalar metrics are not exported (they are listed in `--report` and `tpl/README.md`).
- **Units and tolerances absent from Maestro:** Maestro does not store metric units, comparison tolerances, or parameter units; `--defaults` fills guessed units and a `0.1%` (`rel: 1.0e-3`) tolerance, which designers should review via `--report` and confirm in `--config`.
