# toa-virtuoso

[中文说明](README.zh.md)

`toa-virtuoso` exports Cadence Virtuoso schematics and Maestro verification views into [TOA 0.2](https://true-openaccess.github.io/toa/en/spec/0.2/) drafts:

- **`convert`** — turns an export of [`rnl-virtuoso`](https://github.com/rich-netlist/rnl-virtuoso) (or a directory of RNL 0.4 Spectre netlists) into one interface (`ifc`) and one circuit (`ckt`) draft per cell with ports.
- **`maestro`** — turns a Maestro view (`maestro.sdb`, `active.state`) and its per-test nominal netlists into one testbench (`tbn`) draft per enabled test and one test plan (`tpl`) draft for the view.
- **`next`** — reconciles freshly exported drafts against an already sealed TOA library: drops unchanged drafts, rewrites references to existing object names, and turns changed drafts into next generations (`base` and `.g<N>`).
- **`lib`** — writes a frozen library (`lib`) draft listing the drafts and latest-generation objects in the library, with their readable names and groups.
- **`check`** — checks drafts and sealed objects in a library against TOA 0.2 before sealing.

## Scope

**What `toa-virtuoso` does:**

- Reads offline exports produced on a Virtuoso host (`rnl-virtuoso` exports, copied Maestro views, nominal ADE netlists, and optional Verilog-A / alternate-view exports) and writes TOA 0.2 drafts into a local git repository.
- Keeps foundry/PDK models out of design objects: devices and external libraries are declared via external element-definition files and `dependencies.file` references (optional SHA-256 and `match` strings), never bundled into circuits or test plans.
- Generates readable names matching `toa seal` (`toa-types`).

**What `toa-virtuoso` does not do:**

- It does **not** launch Virtuoso or run simulations.
- It does **not** seal drafts into content-addressed objects (use [`toa seal`](https://github.com/true-openaccess/toa)), nor does it commit or push git repositories.
- It does **not** ship SKILL automation scripts, bundle PDK/foundry files, or read/write local file-mapping tables.

## Requirements

| Tool | Version | Purpose |
|---|---|---|
| [`toa`](https://github.com/true-openaccess/toa/releases) | 0.2 | Sealing (`toa seal`), publishing (`toa source --publish`), verification (`toa check --types`), and test-plan assembly (`toa-tpl assemble`) |
| [`rnl-virtuoso`](https://github.com/rich-netlist/rnl-virtuoso) | 0.11.0+ recommended (0.10.0+ supported) | Exporting Virtuoso schematics and symbols into Spectre netlists with RNL 0.4 drawings (`0.11.0+` adds `masters`, `--skip-library`, and `--generated-on-line=false`) |
| [`rnl`](https://github.com/rich-netlist/rnl) | 0.6+ | Optional for `toa-virtuoso` itself; used by `toa seal` and `toa verify --types` to validate RNL 0.4 netlists and symbols |
| `git` | 2.24+ | A TOA library is a git repository (`toa seal` performs two-pass git tree hashing) |
| Python | 3.6+ (standard library only) | Running the `analyze/main.py` analysis scripts generated inside `tbn` objects |

## Installation

### Prebuilt binaries

Download an archive from [Releases](https://github.com/true-openaccess/toa-virtuoso/releases) and verify it against `SHA256SUMS`:

- Linux x86_64 (`x86_64-unknown-linux-musl`, statically linked)
- Linux aarch64 (`aarch64-unknown-linux-musl`, statically linked)
- Windows x86_64 (`x86_64-pc-windows-msvc`, statically linked CRT)
- macOS Apple Silicon (`aarch64-apple-darwin`)
- macOS Intel (`x86_64-apple-darwin`)

Each archive contains the `toa-virtuoso` executable, `LICENSE`, `README.md`, `README.zh.md`, `CHANGELOG.md`, and `THIRD-PARTY-LICENSES.txt`.

### Build from source

Requires Rust **1.89** or later:

```sh
cargo build --release --locked
```

The executable is written to `target/release/toa-virtuoso` (or `target\release\toa-virtuoso.exe` on Windows).

Run tests (set `TOA` to a built `toa` 0.2 executable to include the end-to-end `toa seal` tests; otherwise those tests are skipped unless `TOA_TEST_REQUIRE_TOA=1` is set):

```sh
TOA=/path/to/toa cargo test --locked
python3 tb/test_tb.py
```

If `rnl` 0.6+ is on `PATH`, you can also run the RNL round-trip check:

```sh
cargo test --locked -- --ignored rnl_reads_what_is_written
```

## Library layout

All drafts are placed flat at the root of the library directory, because `toa seal` rewrites draft-to-draft references within a single directory:

```text
<library>/
  .gitattributes            * -text
  library.yaml              toa: library/1 and title
  toa-virtuoso.yaml         working index of readable names and groups (remove before publishing)
  ifc_draft-amp-core/       toa.yaml  ifc.yaml  symbol.rnl
  ckt_draft-amp-core/       toa.yaml  ckt.yaml  amp_core.scs  eda-symbol.rnl  eda-style.rnl  README.md
  tbn_draft-tb-amp-1/       toa.yaml  tbn.yaml  tb.scs  analyze/main.py  README.md
  tpl_draft-tb-amp/         toa.yaml  tpl.yaml  README.md
  lib_draft-mylib/          toa.yaml  lib.yaml  README.md
```

`toa-virtuoso.yaml` records readable names and groups across `convert`, `maestro`, `next`, and `lib` before sealing. It is not part of TOA 0.2; remove it (or do not stage it in git) before committing and publishing the library.

## End-to-end workflow

### 1. Export schematics from Virtuoso (`rnl-virtuoso`)

On the Virtuoso host, run a read-only export of a top-level cell (or an entire library by omitting `--cell`). With `rnl-virtuoso` 0.11.0+, disable timestamp headers and skip foundry/vendor libraries directly:

```sh
rnl-virtuoso export \
  --project <project-dir> \
  --lib MYLIB \
  --cell top_cell \
  --out <export-dir> \
  --auto-check-save=false \
  --generated-on-line=false \
  --skip-library MY_PDK \
  --skip-library MY_STDCELLS \
  --skip-library analogLib \
  --skip-library basic \
  --skip-library ahdlLib \
  --env-csh <cadence-env-file>
```

Copy `<export-dir>` to the machine where you run `toa-virtuoso` **without line-ending conversion** (netlists must use LF; files containing CR are rejected). Remove any `.rnl` working/log subdirectory before archiving if it contains local paths.

### 2. Convert schematics to `ifc` and `ckt` drafts (`convert`)

```sh
toa-virtuoso convert <export-dir> \
  --into <library> \
  --init \
  --license CC-BY-4.0 \
  --process my_process \
  --devices devices.yaml \
  --device-file ../config/my-process-devices.scs \
  --write-device-file \
  --names names.yaml
```

Key behaviors:

- **`ifc`:** `ifc.yaml` records `module` (converted from the cell name to lowercase-hyphen form, overridable via `--names`) and `pins`. A symbol pin bound to contiguous indexed ports of the same base name becomes one bus pin with `width`. The block symbol is written to `symbol.rnl` as package `<module>-sym`.
- **`ckt`:** `ckt.yaml` records `ifc`, `subckt`, `form`, `process`, `files.netlist`, and `uses`. The circuit's SPDX licence automatically combines `--license` with the licences of any carried RNL symbol/style packages (for example `CC-BY-4.0 AND CC0-1.0`).
- **`form`:** Automatically chosen from the cell's contents: `transistor` (active devices), `passive` (passive devices only), `gates` (standard cells only), `mixed` (devices and standard cells, or ideal + Verilog-A in alternate views), `ideal` (built-in ideal primitives only), `va` (Verilog-A), or `composition` (subcircuits only).
- **Element definition file:** Circuits instantiating process devices or skipped-library cells declare a `dependencies.file` entry pointing to `--device-file` (with SHA-256 unless `--no-sha256` is given, plus any `--device-match` strings). With `--write-device-file`, `toa-virtuoso` writes empty Spectre subcircuit stubs outside the library directory; without it, an existing file (such as a PDK CDL/device file) is read and hashed.
- **Unexported libraries (`--skip-lib` / `skip-libs` / `rnl-virtuoso --skip-library`):** Which libraries are skipped (PDK, foundry standard cells, IO libraries, vendor Verilog-A libraries such as `ahdlLib`) is the user's choice. With `rnl-virtuoso` 0.11.0+, `masters` and `skipped_libraries` in the export report identify external libraries automatically; for 0.10 exports created with `--external=false`, pass `--standard-cells FILE`.
- **Netlist hygiene:**
  - `// Generated on:` timestamp headers before the first statement are stripped for deterministic hashing (still prefer `--generated-on-line=false` in `rnl-virtuoso` 0.11.0+).
  - Top-level `global 0` statements are removed (`0` is always global ground in Spectre) and noted in `README.md`. Any `global` statement naming other nets is preserved verbatim, reported during conversion, and flagged by `check`.
  - Non-identifier cell names (such as hyphenated `amp-core`, written `amp\-core` in Spectre) are normalized to valid Spectre identifiers (`amp_core`) in both definitions and callers, with the original name recorded in `ckt/README.md`.
- **Standalone netlist directory mode:** If your Spectre netlists with RNL 0.4 drawings were not produced by `rnl-virtuoso` (one subcircuit per `*.scs` file), pass `--netlists --source <lib-name>` (and `--package-license` / `--trim-package` if needed).

### 3. Prepare and export Maestro views (`maestro`)

See [Preparing Maestro views](#preparing-maestro-views) below for how to copy views and generate nominal netlists on the Virtuoso host. Once prepared, run a dry-run report first to review guessed units/tolerances and unexported outputs:

```sh
toa-virtuoso maestro <maestro-view-dir> \
  --netlists <netlists-dir> \
  --into <library> \
  --license CC-BY-4.0 \
  --defaults \
  --model-sums model.sha256 \
  --report maestro-report.md \
  --dry-run
```

Fill in the generated YAML configuration from `maestro-report.md`, then export with `--config`:

```sh
toa-virtuoso maestro <maestro-view-dir> \
  --netlists <netlists-dir> \
  --into <library> \
  --license CC-BY-4.0 \
  --config maestro-config.yaml \
  --model-sums model.sha256 \
  --skip-lib ahdlLib \
  --device-dir ../config \
  --report maestro-report.md
```

### 4. Create the frozen library (`lib`) and check drafts (`check`)

```sh
toa-virtuoso lib <library> \
  --name mylib \
  --title "MYLIB analog library" \
  --license CC-BY-4.0

toa-virtuoso check <library>
```

### 5. Seal, publish, and verify (`toa`)

Inside `<library>` (make an initial git commit on your branch first if the repository has no commits yet, or follow your repository's branch setup):

```sh
cd <library>
toa seal ./
rm toa-virtuoso.yaml
toa source . --publish --to https://git.example.org/org/mylib.git --latest
```

Review the disclosure summary printed by `toa source --publish` (model filenames, section names, and file dependencies), then commit with `git` and verify:

```sh
git add -A
git commit -m "Add initial TOA 0.2 objects"
toa check --types .
```

### 6. Re-exporting a sealed library (`next`)

When a Virtuoso design changes and you want to publish a new generation into the same sealed library:

1. Export the updated schematics and/or Maestro views directly into `<library>` with `convert` and `maestro` (leaving sealed objects in place alongside the new drafts).
2. Reconcile drafts against sealed objects with `next`:

   ```sh
   toa-virtuoso next <library> --dry-run
   toa-virtuoso next <library>
   ```

   `next` matches each draft to its newest sealed predecessor of the same type and title (working bottom-up):
   - **Unchanged:** identical files after substituting unchanged draft dependencies with their sealed object names (ignoring `history.json` and the predecessor's `base` line). The draft is removed, references in other drafts are rewritten to the sealed object name, and its entry is removed from `toa-virtuoso.yaml`.
   - **Changed (next generation):** adds `base: <predecessor>` to `toa.yaml` and increments `.g<N>` in `toa-virtuoso.yaml`.
   - **New:** left as a new draft.
   - Drafts that already have `base` are untouched, so running `next` twice is idempotent.
3. Run `lib` (with the same `--title` to create the next generation of the frozen library listing only the latest generation of each series), then `check`, `toa seal ./`, remove `toa-virtuoso.yaml`, `toa source . --publish --to <url> --latest`, `git commit`, and `toa check --types .`.

## Preparing Maestro views

The circuits measured by Maestro (every DUT and its sub-hierarchy) must already exist in `<library>` as drafts or sealed objects. On the Virtuoso host, prepare two required inputs without modifying the source library:

1. **A copy of the Maestro view directory** containing `maestro.sdb` and `active.state`.
   - If the view is an **ADE XL** view (`data.sdb`), migrate a copy in a temporary library first using `maeMigrateADEXLToMaestro` (`maeOpenSetup` does not open ADE XL views directly).
2. **One nominal-corner Spectre netlist per enabled test**, placed at either:
   - `<netlists-dir>/<test>/netlist/input.scs`, or
   - `<netlists-dir>/<test>/input.scs`

   Characters such as `:` in test names (common after migrating ADE XL views, e.g. `MYLIB:tb_amp:1`) may be replaced with `_` in the directory name (`MYLIB_tb_amp_1`).

Optional inputs you can prepare on the Virtuoso host:

- **Testbench schematic drawings (`--drawing CELL=DIR`):** export the testbench cell with `rnl-virtuoso` so `tb.scs` includes RNL 0.4 drawing records (the DUT symbol is bound to its `ifc` `symbol.rnl`; bus-bit net names in the drawing are aligned to ADE's Spectre net names without modifying the electrical netlist; non-DUT instances whose `config` view binds them to Verilog-A keep their schematic symbols with remapped wire terminals; every instance and net name in the drawing is verified against the ADE netlist). If `--drawing` is omitted for a test, export still succeeds (exit code `0`) and produces a valid TOA 0.2 testbench without RNL drawing records, so viewers such as Gazettoa cannot render the testbench schematic; `maestro` prints a note for each testbench without a drawing (showing which cell to export and which `--drawing` option to pass), lists it under `## Testbenches without a drawing` in `--report`, and `toa-virtuoso check` emits an informational `note:` (neither an error nor a warning).
- **Alternate schematic views (`--other-views DIR`):** if a Maestro test uses a `config` view that binds the DUT or a sub-block to another schematic view (such as `schematic_ideal`), export each such cell/view separately with `rnl-virtuoso --view <VIEW> --hierarchy=false` and place it at `<DIR>/<VIEW>/<CELL>/`.
- **Verilog-A files (`--veriloga DIR`):** copy Verilog-A files included by the testbench (or by DUT Verilog-A sub-blocks) into `<DIR>` preserving their absolute path structure (so `/path/to/model.va` is stored at `<DIR>/path/to/model.va`). For vendor Verilog-A libraries (such as `ahdlLib`), pass `--skip-lib ahdlLib --device-dir <dir>` instead of bundling them into design objects.
- **Model checksums (`--model-sums FILE`):** compute SHA-256 digests on the Virtuoso host using `sha256sum` with the exact model paths recorded in Maestro (`<64-hex>  <path>`), and transfer only the checksum text file — never copy foundry model files into the TOA library.

### Headless Virtuoso steps (illustrative SKILL example)

1. Create an empty temporary directory on the Virtuoso host and a temporary `cds.lib` that `INCLUDE`s your project's `cds.lib` and `DEFINE`s a scratch library (e.g. `TMP_EXPORT`), keeping the source library read-only.
2. Copy the testbench cell (and its Maestro or ADE XL view) into `TMP_EXPORT`.
3. Run `virtuoso -nograph -replay prepare_maestro.il` from that temporary directory.

> **Illustrative example only:** `toa-virtuoso` does not ship any `.il` script. The snippet below illustrates the verified Virtuoso SKILL functions (`maeMigrateADEXLToMaestro`, `maeOpenSetup`, `maeCreateNetlistForCorner`, `maeCloseSession`); adapt library, cell, view, and test names to your setup and test in a temporary library.

```lisp
; Illustrative example only — adapt names to your temporary library copy.
; 1. If starting from an ADE XL view, migrate the copied view to Maestro first:
; maeMigrateADEXLToMaestro("TMP_EXPORT" "tb_amp" "adexl" "maestro")

; 2. Open the copied Maestro view and write nominal netlists for each enabled test:
sess = maeOpenSetup("TMP_EXPORT" "tb_amp" "maestro")
maeCreateNetlistForCorner("MYLIB:tb_amp:1" "Nominal" "/tmp/work/netlists/MYLIB_tb_amp_1")
maeCloseSession(?session sess)
exit()
```

Note: ADE may write temporary state directories under `~/.artist_states/` named after the source library. Keep the source library read-only, run from a temporary working directory, and clean up temporary directories afterwards.

### How Maestro maps to TOA 0.2

| Maestro element | TOA 0.2 destination | Notes |
|---|---|---|
| Testbench schematic, stimuli, analyses, `save` | `tbn` (`tb.scs`) | ADE nominal netlist stripped of models, DUT subcircuits, `parameters`, and `temp`; DUT replaced by `socket` instance(s); internal DUT nets referenced by `save`/outputs become `probes` |
| Calculator output expressions | `tbn` (`analyze/main.py`, `metrics`) | Translated to Python calling the embedded runtime; untranslated outputs are listed in `--report` and `README.md` |
| Design variables used by testbench | `tbn` (`parameters`) | Defaults taken from ADE's resolved nominal netlist; `temp` becomes `options.temp` |
| Nominal corner (`_default`) + test `modelFiles` | `tpl` config `nom` | Uses the test's own model list |
| Enabled corners and corner groups | `tpl` configs | Multi-value corner groups expand into `<corner>_0`, `<corner>_1`, ... |
| Global variable sweeps | `tpl` configs `<var>_<k>` | Cartesian product over swept global variables |
| `tests` matrix | `tpl` (`tests`) | Each row `[test, sweeps..., corner]` puts the corner rightmost so corner > global > test, matching Maestro |
| `lt`, `gt`, `range` specs | `tpl` (`requirements`) | Written as `{min, max}` bounds on the test's config |
| Monte Carlo Sampling mode | `tpl` (`mc` config + row) | Method (`process`/`mismatch`/`all`), points, sampling (`lds`/`lhs`/`random`), seed, starting run number |
| Model files + sections | `tpl` (`dependencies.file`, `models`) | Paths stripped to filenames; optional SHA-256 via `--model-sums` and substring checks via `--model-match` |
| Config bindings to Verilog-A or alternate schematic views | `ckt` variants (`references`, no `base`) | Sub-blocks bound to Verilog-A become `form: va` (with `<module>_pins.scs` if port order differs or CDF parameters exist); alternate schematic views (`--other-views`) become `<module>-<view>`; parent hierarchies become `<module>-va-<6hex>` or `<module>-var-<6hex>` |
| Multiple Maestro views on one cell (e.g. `maestro_noise`) | Separate `tbn`/`tpl` drafts | Non-`maestro` view suffix is appended to draft names to avoid collisions |

**Not exported** (reported in `--report` and `tpl/README.md`): optimization modes, device parameter sweeps (`parameters` / `parametersets`), statistical corners (`statvars`), per-test model entries (`modeltest`), model groups (`modelgroupname`), per-corner spec overrides, layout-extracted views (such as `calibre`), and waveform-only tests with no scalar metrics.

## Command reference

```text
toa-virtuoso convert EXPORT_DIR --into LIBRARY --license EXPR [options]
toa-virtuoso convert DIR --netlists --source NAME --into LIBRARY --license EXPR [options]
toa-virtuoso maestro VIEW_DIR --netlists DIR --into LIBRARY --license EXPR [options]
toa-virtuoso next LIBRARY [--dry-run]
toa-virtuoso lib LIBRARY --name NAME --title TEXT --license EXPR [--author TEXT] [--dry-run]
toa-virtuoso check LIBRARY
toa-virtuoso --version | --help
```

### `convert` options

| Option | Description |
|---|---|
| `--into LIBRARY` | Target TOA library directory (required) |
| `--init` | Initialize `LIBRARY` (`.gitattributes`, `library.yaml`) when it is not yet a library |
| `--license EXPR` | SPDX licence expression of the design (required; circuits append carried RNL package licences such as `CC0-1.0`) |
| `--license-file FILE` | Text of a `LicenseRef-` licence, copied into every written object |
| `--process NAME` | Process name recorded in `ckt.yaml` (`specifications.process`, informative) |
| `--author TEXT` | Author credit written into every object |
| `--ckt-name LIB=NAME` | Short circuit name for a source library (repeatable; defaults from source library name) |
| `--names FILE` | Names override file (`LIBRARY/CELL` → module name, title, description) |
| `--devices FILE` | Device table (`@DEVICE` rules, terminals, optional `skip-libs`) |
| `--skip-lib LIB` | Library not exported as TOA objects; cells are treated as devices (repeatable; legacy alias `--external-lib`) |
| `--standard-cells FILE` | Legacy list of standard-cell names (one per line) for `rnl-virtuoso` 0.10 exports created with `--external=false` (unused when report has `masters`) |
| `--device-file FILE` | Element definition file depended on by circuits with devices |
| `--write-device-file` | Write `--device-file` from the devices used and `--devices` table (refuses to overwrite if existing content differs) |
| `--device-match TEXT` | Substring that `--device-file` must contain (`match` in `dependencies.file`; repeatable) |
| `--no-sha256` | Omit `sha256` from the `--device-file` dependency entry |
| `--allow-partial` | Convert cells that succeeded when `rnl-virtuoso` reported failed cells |
| `--netlists` | Read a directory of RNL 0.4 Spectre netlists (`*.scs`, one subcircuit each) without an `rnl-virtuoso` report |
| `--source NAME` | Source library name (required with `--netlists`) |
| `--package-license FILE=EXPR` | SPDX licence expression for an RNL package file other than `eda-symbol.rnl` / `eda-style.rnl` (repeatable) |
| `--trim-package FILE` | Trim this RNL package file per circuit to only the definitions used by that circuit (repeatable) |
| `--dry-run` | Print what would be written without modifying disk |

### `maestro` options

| Option | Description |
|---|---|
| `--netlists DIR` | Directory containing nominal netlists (`DIR/<test>/netlist/input.scs` or `DIR/<test>/input.scs`; required) |
| `--into LIBRARY` | Target TOA library directory containing the DUT `ifc`/`ckt` drafts or objects (required) |
| `--license EXPR` | SPDX licence expression for exported objects (required) |
| `--config FILE` | Optional YAML configuration supplying units, tolerances, descriptions, probes, simulator metadata, expression overrides, and `skip-libs` |
| `--defaults` | Fill missing metric units (guessed from expression, else `unknown`) and tolerance (`{rel: 1.0e-3}`), clearly marked in each metric's description |
| `--drawing CELL=DIR` | `rnl-virtuoso` export directory for testbench cell `CELL` to carry schematic drawings in `tb.scs` (repeatable; when omitted, export still succeeds without RNL drawings and prints/reports how to add `--drawing`) |
| `--model-sums FILE` | `sha256sum` output mapping Maestro model paths to SHA-256 digests |
| `--model-match NAME=TEXT` | Substring that model file `NAME` must contain (`match` in `dependencies.file`; repeatable) |
| `--veriloga DIR` | Directory mirroring absolute paths of Verilog-A files included by netlists (`/a/b.va` → `DIR/a/b.va`) |
| `--other-views DIR` | Root directory of alternate schematic views exported with `rnl-virtuoso --view V --hierarchy=false` (`DIR/V/CELL/`) |
| `--skip-lib LIB` | Unexported library (e.g. `ahdlLib`): Verilog-A modules instantiated in alternate views become devices; included `.va` files become test-plan models (repeatable) |
| `--device-dir DIR` | Output directory for `<library>-devices.scs` stubs generated for `--skip-lib` Verilog-A modules (appends to existing files) |
| `--va-sha256` | Include SHA-256 digests on `--skip-lib` Verilog-A model dependencies (omit for public libraries) |
| `--report FILE` | Write a Markdown designer report (exported/failed/disabled tests, skipped outputs, guessed units/tolerances, unitless parameters, and a starter `--config` YAML) — also written on `--dry-run` |
| `--source LIB/CELL` | Source library and cell name of the Maestro view (default: inferred from `VIEW_DIR`'s parent directories) |
| `--title TEXT` | Override the title of the test plan |
| `--author TEXT` | Author credit written into every object |
| `--init` | Initialize `LIBRARY` if not already initialized |
| `--dry-run` | Print what would be written without modifying disk (still writes `--report` if specified) |

### `next`, `lib`, and `check` options

- `next LIBRARY [--dry-run]` — Reconcile drafts against sealed objects in `LIBRARY`.
- `lib LIBRARY --name NAME --title TEXT --license EXPR [--author TEXT] [--dry-run]` — Write a frozen library (`lib`) draft of all drafts and latest-generation objects in `LIBRARY`.
- `check LIBRARY` — Validate drafts and objects in `LIBRARY` against TOA 0.2 rules (object tree, manifests, type files, draft references, RNL package/netlist rules, and SHA-256/git-tree hashes on sealed objects).

## Configuration file formats

All YAML configuration files are parsed with the **TOA YAML subset** (`toa-core`): quote reserved YAML 1.1 boolean words such as `"y"`, `"n"`, `"yes"`, `"no"`, `"on"`, `"off"` when they appear as strings (for example terminal name `"n"`).

### Device table (`--devices`)

```yaml
# Optional: libraries treated as unexported (same as --skip-lib)
skip-libs: [MY_PDK, MY_STDCELLS]

# Each matched model emits an RNL @DEVICE statement (* matches any characters, ? matches one)
devices:
- {model: "nmos*", terminals: [d, g, s, b], type: nmos}
- {model: "pmos*", terminals: [d, g, s, b], type: pmos}
- {model: "mom*", terminals: ["p", "n"], type: c}   # quote "n" in the TOA YAML subset
```

### Names file (`--names`)

```yaml
cells:
  MYLIB/amp_core:
    name: amp-core
    title: "Two-stage operational amplifier"
    description: "Core gain stage with Miller compensation."
```

### Maestro configuration (`--config`)

Top-level keys apply to all tests in the view; keys under `tests.<test-name>` override top-level values for that test:

```yaml
simulator:
  version: '23.1.0'
  flags: ['+escchars', '+aps']

skip-libs: [ahdlLib]

metrics:
  vnoise:
    unit: V
    tolerance: {rel: 0.02}
    description: "Input-referred integrated noise"
  energy:
    expression: '-(integ(itime(''pss "/VDD_SRC/PLUS") 0 2e-10 " ") * VAR("VDD"))'
    unit: J
    better: lower
    tolerance: {rel: 0.02}
    description: "Energy per switching cycle"

parameters:
  VCM: {unit: V, description: "Input common-mode voltage"}
  VDD: {unit: V, description: "Supply voltage"}

probes:
  out_int: N_INT

tests:
  'MYLIB:tb_amp:1':
    title: "Amplifier AC and noise test"
```

### Model checksums (`--model-sums`)

Standard `sha256sum` format — 64 lowercase hex characters, two spaces, and the exact model file path recorded in Maestro:

```text
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  /pdk/models/models.scs
```

### Standard-cells list (`--standard-cells`, legacy 0.10 fallback)

Plain text, one cell name per line; blank lines and `#` comments are ignored. Not used when the export report comes from `rnl-virtuoso` 0.11.0+ (which includes `masters`).

## Analysis runtime

Every `tbn` draft generated by `maestro` embeds `tb/analyze_runtime.py` verbatim at the top of `analyze/main.py`. The runtime uses Python 3.6+ standard library modules only, parses Spectre PSF ASCII (`-format psfascii`), supports swept families (`Family`), and handles both single-sample (`each`) and batch Monte Carlo runs (reading `sample` from `conditions.json`).

**Translated ADE calculator functions (37 total):**

- **Arithmetic & math:** `+`, `-`, `*`, `/`, `**`, `sqrt`, `abs`, `mag`, `dB20`, `dB10`, `db`, `exp`, `log10`, `int`, `max`, `min`, `pow`
- **Waveform & statistics:** `clip`, `integ`, `iinteg`, `average`, `ymax`, `ymin`, `peakToPeak`, `value` (`?extrapolate`, `?period`, `?xName`), `cross`, `stddev`, `delayMeasure` (`?edge1`, `?nth1`, `?value1`, `?edge2`, `?nth2`, `?value2`)
- **Result & variable access:** `vtime`, `itime`, `VT`, `IT`, `v`, `i`, `vfreq`, `ifreq`, `VDC`, `IDC`, `getData` (`?result`), `rfInputNoise`, `rfOutputNoise`, `VAR`

**Not yet verified against live Spectre/Maestro simulations** (tested on synthetic PSF ASCII files only): `db` (assumed `dB20`), `stddev` (sample standard deviation, dividing by `N - 1`), `delayMeasure`, `value` with `?period` / `?xName`, `VDC` / `IDC`, and `vfreq` / `ifreq` on `.ac` results. Verify numerical agreement against Maestro when using these functions.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | Completed without errors |
| `1` | Problem found (reported on stderr; also returned by `maestro` when any enabled test fails to export, or by `check` when errors are found) |
| `2` | Command-line usage error |

## Licences

- **Tool source code, tests, CI, and documentation:** [MIT License](LICENSE) (`LICENSES/MIT.txt`).
- **Embedded analysis runtime (`tb/analyze_runtime.py`) and synthetic test fixtures (`tests/fixtures/**`):** [CC0 1.0 Universal](LICENSES/CC0-1.0.txt) (see [REUSE.toml](REUSE.toml)). Because `tb/analyze_runtime.py` is embedded verbatim into `analyze/main.py` of each exported testbench (`tbn`), licensing it under CC0-1.0 ensures exported objects carry no additional licence or notice obligations beyond the `--license` chosen for the design.
- **Third-party Rust dependencies:** Listed in `THIRD-PARTY-LICENSES.txt` shipped with each release archive (generated from `Cargo.lock` with `cargo-about`).
