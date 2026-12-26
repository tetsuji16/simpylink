# simpylink

**Simulink R2026b 互換を目指すオープンソースのブロック線図シミュレーター**（Rust + egui GUI / 生成 Python で計算）

An open-source block-diagram simulator that aims to follow Simulink R2026b editing behaviour. You draw a model with Simulink-like mouse and keyboard operations; simpylink generates a plain, readable, standalone Python script (NumPy + SciPy) behind the scenes, runs it in a separate process when you press **Run**, and plots the result in a Scope window.

**[紹介ページと使い方 / Website and guide](https://o-server.main.jp/simpylink/)**

> **Status: v0.4.1.** Editing, Python code generation and simulation work end to end on Linux, Windows and macOS, with ready-made archives on [GitHub Releases](https://github.com/tetsuji16/simpylink/releases). Vector signals, subsystems, multirate models, model variables, zero-crossing detection, SLX import/export and an MCP server are included. Remaining work is tracked issue by issue (see [CHANGELOG.md](CHANGELOG.md)). Compatibility with Simulink R2026b has **not** been verified yet.

## ダウンロード（Download）

ビルド済みのバイナリは [GitHub Releases](https://github.com/tetsuji16/simpylink/releases) にあります。Rust は不要です。

| OS | ファイル |
|---|---|
| Linux x86_64 | `simpylink-vX.Y.Z-x86_64-linux.tar.gz` |
| Windows x86_64 | `simpylink-vX.Y.Z-x86_64-windows.zip` |
| macOS Apple Silicon | `simpylink-vX.Y.Z-aarch64-macos.tar.gz` |
| macOS Intel | `simpylink-vX.Y.Z-x86_64-macos.tar.gz` |

Python は同梱していません。Python 3.10 以上と NumPy・SciPy を入れてから使います。Linux 版は glibc 2.35 以上（Ubuntu 22.04 以降など）で動きます。

```bash
python -m pip install numpy scipy
./simpylink check-python      # Python 環境の確認
./simpylink                   # GUI
```

`SHA256SUMS` でファイルを検証できます。macOS ではアプリが署名されていないため、初回は Finder の右クリック →「開く」が必要な場合があります（未検証）。

## Quick start

```bash
python -m pip install -r python/requirements.txt   # numpy, scipy, pytest
cargo run -p sim_app                                 # GUI
cargo run -p sim_app -- gui tests/fixtures/models/pi_loop.json
cargo run -p sim_app -- run tests/fixtures/models/step_gain_scope.json --out-dir results
cargo run -p sim_app -- codegen tests/fixtures/models/step_gain_scope.json -o step_gain_scope.py
```

CLI `run` creates new result files only: use a new output directory for each run, or one where `results.csv` and `results.meta.json` do not already exist. The script and intermediate results are generated in a private staging directory. Existing files, including an identically named Python script, are not changed. `--keep-script` publishes the script too and refuses a name collision. The result files are published only after a successful, validated run using atomic no-replace hard links (the output filesystem must support them). Metadata is published last; if an external process races publication, the CLI reports any newly published files and never removes an existing destination.

GUI: drag blocks from the Library Browser, drag from an output port to an input port to connect (Ctrl+drag or right-drag on a line to branch), double-click a block for parameters, **Ctrl+T / F5** to run, double-click a Scope to see the result. Set `SIMPYLINK_PYTHON` if Python 3.10+ is not found automatically.

## MCP サーバー（AI アシスタントから使う）

`simpylink mcp` は Model Context Protocol のサーバーを標準入出力で起動します。Claude などの MCP クライアントから、モデルの検証・Python 生成・シミュレーション・SLX の読み書きを呼び出せます。詳しくは [docs/mcp.md](docs/mcp.md)。

```json
{ "mcpServers": { "simpylink": { "command": "simpylink", "args": ["mcp"] } } }
```

## 何を作るか

```text
GUI操作 ─(Command)─▶ Model（JSON 保存） ─compile─▶ Simulation IR ─generate─▶ model.py
model.py ─(python 子プロセス)─▶ results.csv + results.meta.json ─load─▶ Scope 表示
```

- **GUI**：Rust + egui/eframe。ブロック線図キャンバスは独自実装。操作は Simulink R2026b の公式ショートカット表に合わせる（[#21](https://github.com/tetsuji16/simpylink/issues/21)）。
- **生成コード**：Python 標準ライブラリ + NumPy + SciPy のみ。巨大な実行エンジンは持たず、モデルごとに `compute_outputs` / `compute_derivatives` / `update_discrete_states` を持つ通常の Python になる（[#20](https://github.com/tetsuji16/simpylink/issues/20)）。GUI なしで `python model.py --out-dir results` で動く。
- **SLX**：Simulink R2026b 以降の SLX を段階的に読み書きする。内部形式は未公開のため、実機で保存したファイルの調査で確定させ、未対応要素は保持して損失を警告する。元の SLX は上書きしない（[#22](https://github.com/tetsuji16/simpylink/issues/22)）。
- **常駐サーバーなし**のローカルデスクトップアプリ（Windows / Linux / macOS）。

## 設計（Design contracts）

| Issue | 内容 |
|---|---|
| [#16](https://github.com/tetsuji16/simpylink/issues/16) | EPIC：全体計画・マイルストーン・ラベル定義 |
| [#17](https://github.com/tetsuji16/simpylink/issues/17) | Cargo Workspace・クレート責務・依存方向・公開 API・CLI |
| [#18](https://github.com/tetsuji16/simpylink/issues/18) | モデルデータ構造・JSON 形式 v1・Undo/Redo コマンド・診断 |
| [#19](https://github.com/tetsuji16/simpylink/issues/19) | シミュレーション意味論と Simulation IR（連続・離散・実行順・代数ループ） |
| [#20](https://github.com/tetsuji16/simpylink/issues/20) | 生成 Python 形式・Runner プロトコル・結果ファイル |
| [#21](https://github.com/tetsuji16/simpylink/issues/21) | キャンバス座標系・操作状態機械・Simulink R2026b 操作対応表 |
| [#22](https://github.com/tetsuji16/simpylink/issues/22) | SLX 互換戦略 |

予定しているリポジトリ構成：

```text
crates/sim_core        モデル・幾何・式・ブロック登録・検証・編集コマンド
crates/sim_ir          Model → Simulation IR
crates/sim_codegen_py  IR → Python
crates/sim_runner      Python 子プロセス実行・結果読込
crates/sim_slx         SLX 読み書き
crates/sim_gui         egui アプリ
crates/sim_app         バイナリ `simpylink`（GUI + CLI）
python/tests           生成コードの pytest
tests/fixtures         共有モデル JSON・ゴールデン Python
```

## ロードマップ

| マイルストーン | 親 Issue | 内容 |
|---|---|---|
| M0 Project Foundation | [#23](https://github.com/tetsuji16/simpylink/issues/23) | Workspace・基本型・JSON・式パーサ・CI・AGENTS.md |
| M1 Diagram Editor | [#24](https://github.com/tetsuji16/simpylink/issues/24) | キャンバス・選択・配線・分岐・ズーム・Undo・パラメータ・保存 |
| M2 Python Code Generator | [#25](https://github.com/tetsuji16/simpylink/issues/25) | 検証・IR・Python 生成（Constant / Step / Gain / Sum） |
| M3 Executable MVP | [#26](https://github.com/tetsuji16/simpylink/issues/26) | Run/Stop・Scope・E2E（Step → Gain → Scope） |
| M4 Continuous / Discrete | [#27](https://github.com/tetsuji16/simpylink/issues/27) | Integrator・Transfer Fcn・State-Space・Unit Delay・PID・ソルバー設定 |
| M5 SLX Compatibility | [#28](https://github.com/tetsuji16/simpylink/issues/28) | OPC/XML・読込・書込・未対応要素の保持・R2026b 往復検証 |
| M6 Compatibility Expansion | [#29](https://github.com/tetsuji16/simpylink/issues/29) | Subsystem・ベクトル・マルチレート・変数・ブロック拡充 |
| M7 Stable Release | [#30](https://github.com/tetsuji16/simpylink/issues/30) | 3 OS 配布・数値検証・ライセンス監査・v1.0 |

M1 と M2 は並列に進められます。

## Simulink 互換性の表記

互換性は **操作 / 数値 / SLX** を別々に評価し、「確認済み / 部分 / 未対応 / 未検証」の4段階で書きます。Simulink R2026b 実機で確認していないものを「互換」とは書きません。現時点ではすべて **未検証** です。

| 機能 | 操作 | 数値 | SLX | 備考 |
|---|---|---|---|---|
| ベクトル信号（[#162](https://github.com/tetsuji16/simpylink/issues/162)） | 部分 | 部分（R2026b 未検証） | 部分 | 要素ごとの Gain/Sum/Product/Bias/Abs/Saturation/Switch と Integrator/Unit Delay/Discrete-Time Integrator のみ |
| Mux / Demux（[#163](https://github.com/tetsuji16/simpylink/issues/163)） | 部分 | 部分（R2026b 未検証） | 部分 | バス（Bus Creator / Bus Selector）は未対応 |
| Relay（[#236](https://github.com/tetsuji16/simpylink/issues/236)） | 部分 | 部分（R2026b 未検証） | 未検証 | 主時間ステップでのみ切り替わる。ゼロクロッシング検出は未対応 |
| Transport Delay（[#237](https://github.com/tetsuji16/simpylink/issues/237)） | 部分 | 部分（R2026b 未検証） | 未検証 | 主時間ステップの入力履歴を線形補間。Buffer size・Pade order・直達の設定は未対応 |

## 開発の進め方

- 実装は GitHub Issue 単位。ラベル `status:ready` の Issue だけが着手可能です。各 Issue に、変更ファイル・API・実装手順・テスト入力と期待値・テスト失敗時の修正手順が書かれています。
- 実装前に `AGENTS.md`（[#41](https://github.com/tetsuji16/simpylink/issues/41) で作成）と、Issue が参照する設計 Issue を読んでください。
- 1 Issue = 1 Pull Request（本文に `Closes #<番号>`）。

## 必要なもの

- Rust stable（1.95 以上）
- Python 3.10 以上と `numpy>=1.26`, `scipy>=1.11`（`python -m pip install -r python/requirements.txt`）

## More from the author / 作者のほかの公開物

The author's other free tools and open-source software are collected at [御サーバー (o-server.main.jp)](https://o-server.main.jp/), including [Markda](https://o-server.main.jp/markda/) (a source-preserving Markdown editor for VS Code), [Omola](https://o-server.main.jp/omola/) (a Modelica workbench on OpenModelica), [avese](https://o-server.main.jp/avese/) (3D data plots), and [microProject](https://o-server.main.jp/micro-project/) (a Gantt-chart project planner).

作者が無料で公開しているツールとオープンソースソフトは [御サーバー](https://o-server.main.jp/) にまとめています。

## License

MIT — see [LICENSE](LICENSE). Simulink and MATLAB are trademarks of The MathWorks, Inc.; simpylink is not affiliated with or endorsed by MathWorks.
