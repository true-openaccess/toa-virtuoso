# Test fixtures

`small/` is a made-up export of rnl-virtuoso 0.10, in the shape a cell export with hierarchy writes:
the cell `DEMO/TOP` with its subcircuits `DEMO/AMP` and `SHARED/BUF` (a cell of another library, in
its own directory), a report `export-report.json`, and the two packages the netlists name. It holds
no process data: `nmos_demo`, `pmos_demo`, `mom_demo` and `INVX1` only stand for devices of a process
and cells of a standard-cell library.

- The synthetic netlists, configs and reports in `tests/fixtures/` are under CC0-1.0 (see `REUSE.toml`).
- `eda-symbol.rnl` and `eda-style.rnl` are the packages `eda-symbol` 0.2 and `eda-style` 0.2 of
  [rnl-packages](https://github.com/rich-netlist/rnl-packages), as rnl-virtuoso 0.10 bundles them:
  CC0-1.0.

`netlists/` is a made-up directory of Spectre netlists with RNL 0.4 drawings (`blk.scs`, `inv.scs`,
`top.scs`) and an RNL package (`pkg.rnl`) for testing `convert --netlists`.

`maestro/` is a made-up Maestro setup of a testbench `DEMO/tb_inv` (CC0-1.0): `view/` with
`maestro.sdb` and `active.state` as ADE Assembler writes them (a test, its outputs, a spec, a sweep
and a corner), `netlists/DEMO_tb_inv_1/input.scs` as `maeCreateNetlistForCorner` writes it, `library/`
with an interface and a circuit draft of the inverter measured, and the configuration `config.yaml`.
`/pdk/models/demo.scs`, `nmos_demo` and `pmos_demo` only stand for a process.
