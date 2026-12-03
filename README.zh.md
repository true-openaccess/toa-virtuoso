# toa-virtuoso

[English](README.md)

`toa-virtuoso` 将 Cadence Virtuoso 的原理图和 Maestro 验证视图导出为 [TOA 0.2](https://true-openaccess.github.io/toa/zh/spec/0.2/) 草稿：

- **`convert`** — 将 [`rnl-virtuoso`](https://github.com/rich-netlist/rnl-virtuoso) 的导出目录（或一组带 RNL 0.4 画图记录的 Spectre 网表）转为 TOA 0.2 草稿：每个有端口的 cell 出一个模块定义（`ifc`）和一个电路网表（`ckt`）。
- **`maestro`** — 将一个 Maestro 视图（`maestro.sdb`、`active.state`）和各 test 的名义角网表转为草稿：每个启用的 test 出一个测试用例（`tbn`），整个视图出一个测试计划（`tpl`）。
- **`next`** — 将重新导出的草稿与已定稿的 TOA 库对账：删去未改动的草稿并把引用改写为已有对象名，给改动的草稿补上 `base` 和下一代代数（`.g<N>`）。
- **`lib`** — 为库里的草稿和各系列最新一代的对象写出一个冻结库（`lib`）草稿，带可读名和分组。
- **`check`** — 定稿前按 TOA 0.2 规则检查库中的草稿和已定稿对象。

## 做什么与不做什么

**做什么：**

- 读取在 Virtuoso 主机上离线导出的材料（`rnl-virtuoso` 导出、复制出来的 Maestro 视图、ADE 名义角网表，以及可选的 Verilog-A 或其他原理图视图导出），向本地 git 仓库写入 TOA 0.2 草稿。
- 将工艺/代工厂模型留在设计对象之外：器件和不导出的库通过外部元件定义文件和 `dependencies.file`（可选 SHA-256 和 `match` 子串）声明，不打进电路网表或测试计划。
- 使用与 `toa seal` 相同的规则（`toa-types`）生成可读名。

**不做什么：**

- **不**启动 Virtuoso，**不**跑仿真。
- **不**定稿（定稿交给 [`toa seal`](https://github.com/true-openaccess/toa)），也**不**执行 git 提交或推送。
- **不**随工具发布 SKILL 脚本，**不**打包 PDK 或代工厂文件，**不**读写本机文件映射表。

## 环境要求

| 工具 | 版本 | 用途 |
|---|---|---|
| [`toa`](https://github.com/true-openaccess/toa/releases) | 0.2 | 定稿（`toa seal`）、发布前整理（`toa source --publish`）、库检查（`toa check --types`）与测试计划组装（`toa-tpl assemble`） |
| [`rnl-virtuoso`](https://github.com/rich-netlist/rnl-virtuoso) | 建议 0.11.0+（兼容 0.10.0+） | 从 Virtuoso 导出带 RNL 0.4 画图记录的 Spectre 网表与符号（`0.11.0+` 提供 `masters`、`--skip-library` 与 `--generated-on-line=false`） |
| [`rnl`](https://github.com/rich-netlist/rnl) | 0.6+ | `toa-virtuoso` 本身不直接调用；`toa seal` 和 `toa verify --types` 用它核对 RNL 0.4 网表与符号 |
| `git` | 2.24+ | TOA 库是 git 仓库（`toa seal` 需要做两遍 git 树哈希核对） |
| Python | 3.6+（仅标准库） | 运行 `tbn` 对象中生成的 `analyze/main.py` 分析脚本 |

## 安装

### 预编译发布包

从 [Releases](https://github.com/true-openaccess/toa-virtuoso/releases) 下载对应平台的压缩包，并用 `SHA256SUMS` 核对校验值：

- Linux x86_64（`x86_64-unknown-linux-musl`，静态链接）
- Linux aarch64（`aarch64-unknown-linux-musl`，静态链接）
- Windows x86_64（`x86_64-pc-windows-msvc`，静态链接 CRT）
- macOS Apple Silicon（`aarch64-apple-darwin`）
- macOS Intel（`x86_64-apple-darwin`）

每个发布包包含 `toa-virtuoso` 可执行文件、`LICENSE`、`README.md`、`README.zh.md`、`CHANGELOG.md` 和 `THIRD-PARTY-LICENSES.txt`。

### 从源码编译

需要 Rust **1.89** 或更新版本：

```sh
cargo build --release --locked
```

产物位于 `target/release/toa-virtuoso`（Windows 上为 `target\release\toa-virtuoso.exe`）。

运行测试（设置 `TOA` 指向已编译的 `toa` 0.2 可执行文件以运行端到端 `toa seal` 测试；未设置时对应测试会跳过，设置 `TOA_TEST_REQUIRE_TOA=1` 可强制要求不跳过）：

```sh
TOA=/path/to/toa cargo test --locked
python3 tb/test_tb.py
```

若 `PATH` 上已安装 `rnl` 0.6+，还可运行 RNL 回读测试：

```sh
cargo test --locked -- --ignored rnl_reads_what_is_written
```

## 库的目录结构

所有草稿平铺在库根目录，因为 `toa seal` 在同一目录内替换草稿间的相互引用：

```text
<库目录>/
  .gitattributes            * -text
  library.yaml              toa: library/1 与库标题
  toa-virtuoso.yaml         本工具记录可读名与分组的工作索引（发布前删除）
  ifc_draft-amp-core/       toa.yaml  ifc.yaml  symbol.rnl
  ckt_draft-amp-core/       toa.yaml  ckt.yaml  amp_core.scs  eda-symbol.rnl  eda-style.rnl  README.md
  tbn_draft-tb-amp-1/       toa.yaml  tbn.yaml  tb.scs  analyze/main.py  README.md
  tpl_draft-tb-amp/         toa.yaml  tpl.yaml  README.md
  lib_draft-mylib/          toa.yaml  lib.yaml  README.md
```

`toa-virtuoso.yaml` 在定稿前供 `convert`、`maestro`、`next`、`lib` 传递可读名和分组。它不属于 TOA 0.2 规范，提交和发布库之前请删除（或不要加入 git 暂存区）。

## 从导出到发布的完整流程

### 1. 在 Virtuoso 主机上导出原理图（`rnl-virtuoso`）

只读导出一个顶层 cell（省略 `--cell` 可整库导出）。使用 `rnl-virtuoso` 0.11.0+ 时，建议关闭网表头时间戳，并直接跳过 PDK 和厂商库：

```sh
rnl-virtuoso export \
  --project <工程目录> \
  --lib MYLIB \
  --cell top_cell \
  --out <导出目录> \
  --auto-check-save=false \
  --generated-on-line=false \
  --skip-library MY_PDK \
  --skip-library MY_STDCELLS \
  --skip-library analogLib \
  --skip-library basic \
  --skip-library ahdlLib \
  --env-csh <Cadence 环境文件>
```

将 `<导出目录>` 拷回本机，**不要转换换行符**（网表必须为 LF；包含 CR 的网表会被拒绝）。归档前可去掉包含本机路径的 `.rnl` 日志工作目录。

### 2. 转换原理图为 `ifc` 和 `ckt` 草稿（`convert`）

```sh
toa-virtuoso convert <导出目录> \
  --into <库目录> \
  --init \
  --license CC-BY-4.0 \
  --process my_process \
  --devices devices.yaml \
  --device-file ../config/my-process-devices.scs \
  --write-device-file \
  --names names.yaml
```

主要行为：

- **`ifc`：** `ifc.yaml` 写入 `module`（由 cell 名转为小写加连字符，可用 `--names` 覆盖）和 `pins`。符号中绑到连续同基名编号端口的引脚合写为一个带 `width` 的总线引脚；块符号写入 `symbol.rnl`（包名 `<module>-sym`）。
- **`ckt`：** `ckt.yaml` 写入 `ifc`、`subckt`、`form`、`process`、`files.netlist` 和 `uses`。电路网表的 SPDX 许可证会自动合并 `--license` 与随对象携带的 RNL 符号/样式包许可证（例如 `CC-BY-4.0 AND CC0-1.0`）。
- **`form`：** 按单元内容自动选择：`transistor`（含有源器件）、`passive`（仅无源器件）、`gates`（仅标准单元）、`mixed`（器件与标准单元混用，或其他视图中理想元件与 Verilog-A 混用）、`ideal`（仅仿真器内置理想元件）、`va`（Verilog-A）或 `composition`（仅子电路）。
- **元件定义文件：** 用到工艺器件或不导出库单元的电路网表会在 `dependencies.file` 中声明 `--device-file`（默认附 SHA-256，可用 `--no-sha256` 省略，另可附 `--device-match` 子串）。加 `--write-device-file` 时工具在库外写出每个器件的空 Spectre 子电路桩；不加时则读取并哈希用户已有文件（例如 PDK 的 CDL/器件定义文件）。
- **不导出的库（`--skip-lib` / `skip-libs` / `rnl-virtuoso --skip-library`）：** 哪些库不导出（PDK、标准单元库、IO 库、厂商 Verilog-A 库如 `ahdlLib`）由用户决定。`rnl-virtuoso` 0.11.0+ 的导出报告包含 `masters` 和 `skipped_libraries`，工具可直接识别；旧版 0.10 用 `--external=false` 导出的报告需配合 `--standard-cells FILE`。
- **网表规范化：**
  - 第一条语句前的 `// Generated on:` 时间戳行会被去除，以保证重导可复现（仍建议在 `rnl-virtuoso` 0.11.0+ 打开 `--generated-on-line=false`）。
  - 最外层仅含 `global 0` 的语句会被去除（Spectre 中 `0` 本就是全局地），并在 `README.md` 说明；含其他网名的 `global` 会原样保留并提示，同时 `check` 会给出警告。
  - 非标识符 cell 名（如含连字符的 `amp-core`，Spectre 写为 `amp\-core`）会在本单元和上层调用处统一改名为合法标识符（`amp_core`），原名记在 `ckt/README.md`。
- **独立网表目录模式：** 若输入的带 RNL 0.4 画图记录的 Spectre 网表不是由 `rnl-virtuoso` 导出的（每个 `*.scs` 定义一个子电路），可加 `--netlists --source <源库名>`（按需配合 `--package-license`、`--trim-package`）。

### 3. 准备并导出 Maestro 视图（`maestro`）

如何安全地从 Virtuoso 主机准备视图副本和名义角网表，见下文[准备 Maestro 视图](#准备-maestro-视图)。准备好之后，建议先用 `--dry-run` 配合 `--report` 生成报告，确认工具猜测的单位、容差以及未导出的输出：

```sh
toa-virtuoso maestro <Maestro 视图目录> \
  --netlists <网表目录> \
  --into <库目录> \
  --license CC-BY-4.0 \
  --defaults \
  --model-sums model.sha256 \
  --report maestro-report.md \
  --dry-run
```

根据 `maestro-report.md` 末尾生成的配置草稿补全单位、容差与说明，再用 `--config` 正式导出：

```sh
toa-virtuoso maestro <Maestro 视图目录> \
  --netlists <网表目录> \
  --into <库目录> \
  --license CC-BY-4.0 \
  --config maestro-config.yaml \
  --model-sums model.sha256 \
  --skip-lib ahdlLib \
  --device-dir ../config \
  --report maestro-report.md
```

### 4. 生成冻结库（`lib`）并自查（`check`）

```sh
toa-virtuoso lib <库目录> \
  --name mylib \
  --title "MYLIB analog library" \
  --license CC-BY-4.0

toa-virtuoso check <库目录>
```

### 5. 定稿、发布前整理与检查（`toa`）

进入 `<库目录>`（若仓库尚未有任何提交，请先按仓库分支约定建立初始提交）：

```sh
cd <库目录>
toa seal ./
rm toa-virtuoso.yaml
toa source . --publish --to https://git.example.org/org/mylib.git --latest
```

核对 `toa source --publish` 报出的待公开值（模型文件名、段名与文件依赖），确认无误后用 `git` 提交并跑库检查：

```sh
git add -A
git commit -m "Add initial TOA 0.2 objects"
toa check --types .
```

### 6. 对已定稿的库重新导出（`next`）

当 Virtuoso 中的设计有修改、需要在同一已定稿库中出新一代对象时：

1. 直接用 `convert` 和/或 `maestro` 把新草稿导出到 `<库目录>` 中（与已定稿对象并排存放）。
2. 运行 `next` 对账：

   ```sh
   toa-virtuoso next <库目录> --dry-run
   toa-virtuoso next <库目录>
   ```

   `next` 自底向上为每个草稿查找库中同类型、同标题的最新已定稿前任：
   - **未改动：** 把依赖中未改动的草稿替换为已有对象名后，文件内容与前任完全一致（不含 `history.json` 和前任的 `base` 行）。工具会删除该草稿，将其它草稿中的引用改为对象名，并从 `toa-virtuoso.yaml` 中移除对应项。
   - **有改动（下一代）：** 在 `toa.yaml` 中写入 `base: <前任>`，并把 `toa-virtuoso.yaml` 中的 `.g<N>` 递增。
   - **新对象：** 保持为新草稿。
   - 已有 `base` 的草稿保持不变，因此重复执行 `next` 幂等。
3. 用相同 `--title` 运行 `lib`（生成冻结库的下一代，仅列出各系列最新一代对象），再依次执行 `check`、`toa seal ./`、删除 `toa-virtuoso.yaml`、`toa source . --publish --to <地址> --latest`、`git commit` 与 `toa check --types .`。

## 准备 Maestro 视图

被测电路（DUT 及其下层子电路）必须已作为草稿或已定稿对象存在于 `<库目录>` 中。在 Virtuoso 主机上只读准备以下两项必要输入（不改源库）：

1. **Maestro 视图目录的副本**，包含 `maestro.sdb` 和 `active.state`。
   - 若原视图是 **ADE XL**（`data.sdb`），必须先在临时库的副本上用 `maeMigrateADEXLToMaestro` 迁移为 Maestro 视图（`maeOpenSetup` 不能直接打开 ADE XL 视图）。
2. **每个启用 test 的名义角 Spectre 网表**，按以下任一路径存放：
   - `<网表目录>/<test>/netlist/input.scs`，或
   - `<网表目录>/<test>/input.scs`

   从 ADE XL 迁移来的 test 名常包含 `:`（例如 `MYLIB:tb_amp:1`），目录名中可将这类字符替换为 `_`（如 `MYLIB_tb_amp_1`）。

按需准备的可选输入：

- **测试台原理图画图（`--drawing CELL=DIR`）：** 用 `rnl-virtuoso` 导出测试台 cell，使 `tb.scs` 带有 RNL 0.4 画图记录（被测块符号绑定到其 `ifc` 的 `symbol.rnl`；图中的总线位网名按 ADE 的 Spectre 网名对齐而不改动电路网表；被 `config` 绑到 Verilog-A 的非 DUT 实例保留原理图符号并重映射连线端子序号；图中的每个实例名和网名都会与 ADE 网表核对，对不上则报错）。若未给某个测试传 `--drawing`，导出仍正常成功（退出码 `0`），生成的 `tbn` 符合 TOA 0.2 规范但网表里不含 RNL 画图记录，Gazettoa 等查看器无法画出测试台原理图；此时 `maestro` 会在输出里逐个提示缺少画图的测试用例、应导出的单元以及需要补充的 `--drawing` 参数，在 `--report` 报告中单列“无画图测试用例”表，且 `toa-virtuoso check` 会给出一条提示（`note:`，既不是错误也不是警告）。
- **其他原理图视图（`--other-views DIR`）：** 若测试通过 `config` 视图把被测块或子块绑到其他原理图视图（例如 `schematic_ideal`），需用 `rnl-virtuoso --view <视图> --hierarchy=false` 分别导出，按 `<DIR>/<视图>/<CELL>/` 放置。
- **Verilog-A 文件（`--veriloga DIR`）：** 将测试台或被测块子模块包含的 `.va` 文件按服务器绝对路径结构拷入 `<DIR>`（例如 `/path/to/model.va` 放于 `<DIR>/path/to/model.va`）。对于厂商 Verilog-A 库（如 `ahdlLib`），请使用 `--skip-lib ahdlLib --device-dir <目录>`，不要将其打进设计对象。
- **模型文件校验值（`--model-sums FILE`）：** 在 Virtuoso 主机上按 Maestro 记录的模型路径跑 `sha256sum`，只把校验文本文件拷回本机，切勿将代工厂模型文件拷入 TOA 库。

### 无头 Virtuoso 准备步骤（示例 SKILL）

1. 在 Virtuoso 主机建一个空临时目录和临时 `cds.lib`，在其中 `INCLUDE` 项目原有的 `cds.lib` 并 `DEFINE` 一个临时库（如 `TMP_EXPORT`），保持源库只读。
2. 将测试台 cell（及其 Maestro 或 ADE XL 视图）复制到 `TMP_EXPORT`。
3. 在该临时目录中执行 `virtuoso -nograph -replay prepare_maestro.il`。

> **仅为示例：** `toa-virtuoso` 不随工具发布任何 `.il` 脚本。以下片段仅展示经过验证的 SKILL 函数调用方式（`maeMigrateADEXLToMaestro`、`maeOpenSetup`、`maeCreateNetlistForCorner`、`maeCloseSession`），请按实际环境修改库名、单元名、视图名和 test 名并在临时库中使用。

```lisp
; 仅为示例 — 请改为你的临时库副本中的实际名称
; 1. 若原视图为 ADE XL，先在临时库副本上迁移为 Maestro：
; maeMigrateADEXLToMaestro("TMP_EXPORT" "tb_amp" "adexl" "maestro")

; 2. 打开临时库中的 Maestro 视图，为每个启用的 test 生成名义角网表：
sess = maeOpenSetup("TMP_EXPORT" "tb_amp" "maestro")
maeCreateNetlistForCorner("MYLIB:tb_amp:1" "Nominal" "/tmp/work/netlists/MYLIB_tb_amp_1")
maeCloseSession(?session sess)
exit()
```

注意：ADE 可能在 `~/.artist_states/` 下按**源库名**写入临时状态目录。请保持源库只读、在临时工作目录下运行，并在完成后清理临时文件。

### Maestro 到 TOA 0.2 的对应关系

| Maestro 中的内容 | TOA 0.2 去处 | 说明 |
|---|---|---|
| 测试台原理图、激励、分析、`save` | `tbn`（`tb.scs`） | 去掉模型、DUT 子电路、`parameters` 和 `temp` 后的 ADE 名义网表；DUT 改为 `socket` 实例；被 `save`/输出引用的 DUT 内部节点成为 `probes` |
| 计算器输出表达式 | `tbn`（`analyze/main.py`、`metrics`） | 自动翻译为调用内嵌运行时的 Python；无法翻译的输出记在 `--report` 和 `README.md` |
| 测试台用到的设计变量 | `tbn`（`parameters`） | 默认值取 ADE 名义角网表中解析后的值；`temp` 声明为 `options.temp` |
| 名义角（`_default`）与 test 的 `modelFiles` | `tpl` 的 `nom` config | 使用该 test 自身的模型列表 |
| 启用的角与角组 | `tpl` 的角 config | 含多值变量的角组展开为 `<角>_0`、`<角>_1`…… |
| 全局变量扫描 | `tpl` 的 `<变量>_<k>` config | 多个全局变量扫描取笛卡儿积 |
| 测试矩阵 | `tpl`（`tests`） | 每行 `[test, 扫描…, 角]`，角在最右，优先级“角 > 全局 > test”与 Maestro 一致 |
| `lt`、`gt`、`range` 规格 | `tpl`（`requirements`） | 写在该 test 的 config 上，形式为 `{min, max}` |
| Monte Carlo 采样模式 | `tpl`（`mc` config 与行） | 方法（`process`/`mismatch`/`all`）、样本数、采样方式（`lds`/`lhs`/`random`）、种子、起始序号 |
| 模型文件与段 | `tpl`（`dependencies.file`、`models`） | 路径去目录只留文件名；通过 `--model-sums` 写 SHA-256、通过 `--model-match` 写子串校验 |
| `config` 绑定到 Verilog-A 或其他原理图视图 | `ckt` 变体（写 `references`，不写 `base`） | Verilog-A 子块出 `form: va`（端口顺序不同或带 CDF 参数时附加 `<模块>_pins.scs` 外壳）；其他原理图视图（`--other-views`）出 `<module>-<视图>`；上层出 `<module>-va-<6位>` 或 `<module>-var-<6位>` 变体 |
| 同一 cell 的多个 Maestro 视图（如 `maestro_noise`） | 各自的 `tbn`/`tpl` 草稿 | 非 `maestro` 视图的后缀附加到草稿名中，避免覆盖 |

**不导出的内容**（会在 `--report` 和 `tpl/README.md` 中列出）：优化模式、器件参数扫描（`parameters`/`parametersets`）、统计角（`statvars`）、按 test 单独指定的模型（`modeltest`）、模型组（`modelgroupname`）、按角覆盖的规格、版图提取视图（如 `calibre`），以及只有波形没有标量指标的 test。

## 命令与选项参考

```text
toa-virtuoso convert EXPORT_DIR --into LIBRARY --license EXPR [options]
toa-virtuoso convert DIR --netlists --source NAME --into LIBRARY --license EXPR [options]
toa-virtuoso maestro VIEW_DIR --netlists DIR --into LIBRARY --license EXPR [options]
toa-virtuoso next LIBRARY [--dry-run]
toa-virtuoso lib LIBRARY --name NAME --title TEXT --license EXPR [--author TEXT] [--dry-run]
toa-virtuoso check LIBRARY
toa-virtuoso --version | --help
```

### `convert` 选项

| 选项 | 说明 |
|---|---|
| `--into LIBRARY` | 目标 TOA 库目录（必填） |
| `--init` | 当 `LIBRARY` 尚未初始化时，先写入 `.gitattributes` 和 `library.yaml` |
| `--license EXPR` | 设计的 SPDX 许可证表达式（必填；电路网表会自动附加携带的 RNL 包许可证如 `CC0-1.0`） |
| `--license-file FILE` | `LicenseRef-` 许可证全文文件，拷入每个写出的对象 |
| `--process NAME` | 写入 `ckt.yaml` 的工艺名（`specifications.process`，仅供阅读） |
| `--author TEXT` | 写入每个对象的作者署名 |
| `--ckt-name LIB=NAME` | 指定某个源库在可读名中的电路短名（可重复；默认由源库名推导） |
| `--names FILE` | 名称映射文件（按 `LIBRARY/CELL` 指定模块名、标题、说明） |
| `--devices FILE` | 器件表（`@DEVICE` 匹配规则、端子列表，以及可选 `skip-libs`） |
| `--skip-lib LIB` | 不导出为对象的库，其单元一律按器件处理（可重复；旧别名 `--external-lib`） |
| `--standard-cells FILE` | 兼容 `rnl-virtuoso` 0.10 `--external=false` 导出的标准单元名单（每行一个；报告含 `masters` 时不使用） |
| `--device-file FILE` | 含器件的电路网表依赖的元件定义文件 |
| `--write-device-file` | 按本次导出用到的器件与 `--devices` 写出 `--device-file`（若已有内容不同则拒绝覆盖） |
| `--device-match TEXT` | `--device-file` 必须包含的子串（`dependencies.file` 的 `match`；可重复） |
| `--no-sha256` | 不在 `--device-file` 的文件依赖中写 `sha256` |
| `--allow-partial` | 当 `rnl-virtuoso` 报告部分 cell 失败时，仍转换其余成功导出的 cell |
| `--netlists` | 直接读取带 RNL 0.4 画图记录的 Spectre 网表目录（每个 `*.scs` 一个子电路），不读 `rnl-virtuoso` 报告 |
| `--source NAME` | 源库名（与 `--netlists` 一起使用，必填） |
| `--package-license FILE=EXPR` | 为 `eda-symbol.rnl`/`eda-style.rnl` 以外的 RNL 包指定 SPDX 许可证表达式（可重复） |
| `--trim-package FILE` | 按电路裁剪指定 RNL 包，每个电路只保留自己用到的定义（可重复） |
| `--dry-run` | 只打印将要写出的内容，不写磁盘 |

### `maestro` 选项

| 选项 | 说明 |
|---|---|
| `--netlists DIR` | 存放各 test 名义角网表的目录（`DIR/<test>/netlist/input.scs` 或 `DIR/<test>/input.scs`；必填） |
| `--into LIBRARY` | 目标 TOA 库目录，其中须已有被测电路的 `ifc`/`ckt` 草稿或对象（必填） |
| `--license EXPR` | 导出对象的 SPDX 许可证表达式（必填） |
| `--config FILE` | 可选 YAML 配置，补充单位、容差、说明、探针名、仿真器版本/选项、表达式覆盖和 `skip-libs` |
| `--defaults` | 为未配置的指标补全猜测单位（猜不出写 `unknown`）和默认容差 `{rel: 1.0e-3}`，并在指标说明中注明为默认值 |
| `--drawing CELL=DIR` | 测试台 cell 的 `rnl-virtuoso` 导出目录，为 `tb.scs` 保留原理图画图记录（可重复；省略时导出仍成功但不含 RNL 画图，并在输出和 `--report` 中提示如何补传） |
| `--model-sums FILE` | `sha256sum` 格式的模型校验值文件（路径需与 Maestro 记录的一致） |
| `--model-match NAME=TEXT` | 模型文件 `NAME` 必须包含的子串（`dependencies.file` 的 `match`；可重复） |
| `--veriloga DIR` | 网表包含的 Verilog-A 文件镜像目录（`/a/b.va` 对应 `DIR/a/b.va`） |
| `--other-views DIR` | 其他原理图视图导出根目录（`rnl-virtuoso --view V --hierarchy=false`，目录结构 `DIR/V/CELL/`） |
| `--skip-lib LIB` | 不导出的库（如 `ahdlLib`）：其他视图实例化的 Verilog-A 模块按器件处理，网表包含的 `.va` 写入测试计划模型依赖（可重复） |
| `--device-dir DIR` | 输出 `--skip-lib` 的 `<库>-devices.scs` 元件定义桩文件的目录（已有文件时只追加） |
| `--va-sha256` | 为 `--skip-lib` 的 Verilog-A 模型依赖写入 SHA-256（公开库请勿启用） |
| `--report FILE` | 生成给设计者的 Markdown 报告（已导出/未导出/停用 test、略过输出、猜测单位/容差、缺单位参数及配置草稿；`--dry-run` 时也会写出） |
| `--source LIB/CELL` | 视图的源库与 cell 名（默认从 `VIEW_DIR` 上级目录推断） |
| `--title TEXT` | 覆盖测试计划标题 |
| `--author TEXT` | 写入每个对象的作者署名 |
| `--init` | 当 `LIBRARY` 尚未初始化时先初始化 |
| `--dry-run` | 只打印将要写出的内容，不写库文件（若指定了 `--report` 仍会写出报告） |

### `next`、`lib` 与 `check` 选项

- `next LIBRARY [--dry-run]` — 将 `LIBRARY` 中的草稿与已定稿对象对账。
- `lib LIBRARY --name NAME --title TEXT --license EXPR [--author TEXT] [--dry-run]` — 为 `LIBRARY` 中的草稿和各系列最新已定稿对象写出冻结库（`lib`）草稿。
- `check LIBRARY` — 按 TOA 0.2 规则检查 `LIBRARY` 中的草稿与对象（目录树、清单、类型文件、草稿引用、RNL 包/网表规则，以及已定稿对象的树哈希）。

## 配置文件格式

所有 YAML 配置文件均按 **TOA YAML 子集**（`toa-core`）解析：YAML 1.1 的布尔保留词（如 `"y"`、`"n"`、`"yes"`、`"no"`、`"on"`、`"off"`）作为字符串出现时**必须加引号**（例如端子名 `"n"`）。

### 器件表（`--devices`）

```yaml
# 可选：不导出的库（等同于 --skip-lib）
skip-libs: [MY_PDK, MY_STDCELLS]

# 每条匹配到的模型写出一条 RNL @DEVICE 语句（* 匹配任意串，? 匹配单字符）
devices:
- {model: "nmos*", terminals: [d, g, s, b], type: nmos}
- {model: "pmos*", terminals: [d, g, s, b], type: pmos}
- {model: "mom*", terminals: ["p", "n"], type: c}   # TOA YAML 子集中 "n" 必须加引号
```

### 名称表（`--names`）

```yaml
cells:
  MYLIB/amp_core:
    name: amp-core
    title: "Two-stage operational amplifier"
    description: "Core gain stage with Miller compensation."
```

### Maestro 配置（`--config`）

顶层键对视图中所有 test 生效；`tests.<test 名>` 下的同名键覆盖顶层设置：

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

### 模型校验值（`--model-sums`）

标准 `sha256sum` 格式——64 位小写十六进制哈希、两个空格、Maestro 记录的模型文件路径：

```text
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  /pdk/models/models.scs
```

### 标准单元名单（`--standard-cells`，兼容 0.10）

纯文本，每行一个单元名，空行和 `#` 注释行忽略。使用 `rnl-virtuoso` 0.11.0+（报告含 `masters`）时无需提供。

## 分析运行时

`maestro` 生成的每个 `tbn` 草稿都会将 `tb/analyze_runtime.py` 原样嵌入 `analyze/main.py` 头部。该运行时只依赖 Python 3.6+ 标准库，读取 Spectre PSF ASCII（`-format psfascii`），支持扫描族（`Family`），并支持单样本（`each`）与批量（`batch`）Monte Carlo 结果（通过 `conditions.json` 的 `sample` 字段识别）。

**支持自动翻译的 ADE 计算器函数（共 37 个）：**

- **运算与数学：** `+`、`-`、`*`、`/`、`**`、`sqrt`、`abs`、`mag`、`dB20`、`dB10`、`db`、`exp`、`log10`、`int`、`max`、`min`、`pow`
- **波形与统计：** `clip`、`integ`、`iinteg`、`average`、`ymax`、`ymin`、`peakToPeak`、`value`（`?extrapolate`、`?period`、`?xName`）、`cross`、`stddev`、`delayMeasure`（`?edge1`、`?nth1`、`?value1`、`?edge2`、`?nth2`、`?value2`）
- **结果与变量读取：** `vtime`、`itime`、`VT`、`IT`、`v`、`i`、`vfreq`、`ifreq`、`VDC`、`IDC`、`getData`（`?result`）、`rfInputNoise`、`rfOutputNoise`、`VAR`

**尚未在真实 Spectre/Maestro 仿真上核实的函数**（仅在合成 PSF ASCII 文件上测试过）：`db`（按 `dB20` 处理）、`stddev`（样本标准差，除以 `N - 1`）、`delayMeasure`、带 `?period`/`?xName` 的 `value`、`VDC`/`IDC`，以及 `.ac` 结果上的 `vfreq`/`ifreq`。使用这些函数时请与 Maestro 数值核对。

## 退出码

| 退出码 | 含义 |
|---|---|
| `0` | 完成且无错误 |
| `1` | 发现问题（原因输出到标准错误；`maestro` 中有任一启用 test 未导出、或 `check` 发现错误时亦返回 1） |
| `2` | 命令行用法错误 |

## 许可证

- **工具源代码、测试、CI 与文档：** [MIT 许可证](LICENSE)（`LICENSES/MIT.txt`）。
- **内嵌分析运行时（`tb/analyze_runtime.py`）与合成测试夹具（`tests/fixtures/**`）：** [CC0 1.0 Universal](LICENSES/CC0-1.0.txt)（见 [REUSE.toml](REUSE.toml)）。由于 `tb/analyze_runtime.py` 会原样嵌入每个导出 `tbn` 对象的 `analyze/main.py`，采用 CC0-1.0 可确保导出的测试用例对象不会引入 `--license` 之外的额外许可证或声明义务。
- **第三方 Rust 依赖：** 每个发布包均附带由 `cargo-about` 从 `Cargo.lock` 生成的 `THIRD-PARTY-LICENSES.txt`。
