> Source: https://github.com/tetsuji16/simpylink/issues/20 (copied on 2026-11-07)

> 計画ID: `DES-04` ／ 親: #16 ／ Blocked by: #19

# [DES-04] 設計契約：生成 Python コード形式・Runner プロトコル・結果ファイル

> **設計契約**。生成コードは `generator format 1`。生成器の実装バージョン、生成形式、結果ファイルの `format_version` は別々に管理する。互換性を保つ内部実装・追加機能の変更では形式番号を維持してよい。既存の単独実行 CLI、実行に必要な依存関係、結果ファイルの読み取り契約を非互換に変更する場合は、影響する形式番号を更新し、移行方法と検証条件を本契約に記載する。
>
> §1〜§4 は現行の生成コードに合わせて改訂した。§5〜§8 は今回変更しない。既存の追補を含めた GitHub #20 本文との同期、Runner の型、一時ファイル削除などとの整合は #20 の別の残作業。ここで #20 全体の完了や Simulink R2026b 実機との互換を保証しない。

## 1. 生成コードの原則
1. 依存は Python 標準ライブラリ + NumPy + SciPy のみ。simpylink の Python パッケージは存在しない。
2. GUI なしで `python <file>.py --out-dir <dir>` で実行できる。
3. ファイルは **2部構成**：(a) モデル固有部（設定・パラメータ・状態・`compute_outputs` 等）、(b) **固定ランタイム**（同じ生成器リビジョンでは全モデルで1文字も変わらない `simulate()` / `main()` 等）。
4. 決定的：同一生成器リビジョン・同一生成器バージョン指定・同じ IR から同じバイト列。タイムスタンプを埋め込まない。改行は `\n`、末尾改行1つ、インデントは空白4、行末空白なし。
5. 浮動小数点リテラル：Rust の `format!("{:?}", v)`（例 `3.0`, `0.001`, `1e-6`）。`+∞` → `math.inf`、`−∞` → `-math.inf`。NaN は IR 段階で禁止。

## 2. ファイル構成（この順序で出力する）

| 節 | 内容 |
|---|---|
| ヘッダ | shebang、docstring（Model 名、Generator 版）、import |
| `MODEL_NAME` | `MODEL_NAME = "<model_name>"`（JSON 文字列エスケープ） |
| Simulation settings | START_TIME, STOP_TIME, OUTPUT_STEP, SOLVER, REL_TOL, ABS_TOL, MAX_STEP, FIXED_STEP（可変ステップは `None`、固定ステップは具体値）、必要な場合 `AUTO_SPAN_STEP = True` |
| Model variables | モデル変数があるときだけ。`MODEL_VARIABLES = { "名前": 値,  # 名前 = 式 }`（名前順、スカラーは float、行列は行のリスト）。情報表示のみで計算には使わない（パラメータ定数は評価済みの値で出る、#156） |
| Block parameters | 実行順ではなく **sid 昇順** に `# <name> (SID n)` + 定数。パラメータの無いブロックは出力しない |
| States, rates and logging | NUM_CONT_STATES, X0, NUM_DISC_STATES, D0, DISCRETE_RATES, BREAKPOINTS、必要な場合 SCHEDULE_BREAKPOINTS、SCHEDULE_TIME_DECIMALS, NUM_ZERO_CROSSINGS, LOG_CHANNELS |
| モデル固有の補助関数 | 必要な場合のみ。固定ランタイムに先立って出力する |
| `compute_outputs(t, x, d, t_seg, hits=())`（離散 ZOH がある場合は `hits=None`） | 実行順に `# <name> (SID n)` + 代入文。出力の無いブロック（Scope, Outport）は出力しない。最後に全信号の dict を返す（キーは実行順） |
| `compute_derivatives(t, x, d, t_seg)` | 連続状態ブロックごとに `dx[i] = ...`（sid 昇順） |
| `zero_crossing_signals(t, x, d, t_seg)` | ゼロクロッシングがあるモデルのみ |
| `update_discrete_states(t, x, d, y, hits)` | 離散ブロックごとに `if <rate> in hits:` ブロック（sid 昇順） |
| `log_values(y)` | LOG_CHANNELS 順にリスト |
| 固定ランタイム | §4 の実ファイルの全文をそのまま連結 |

## 3. 正解例：Step → Gain → Scope（ゴールデン、`tests/fixtures/expected/step_gain_scope.py`）

入力モデル：[step_gain_scope.json](../../tests/fixtures/models/step_gain_scope.json)。同一リビジョンにコミットされた [step_gain_scope.py](../../tests/fixtures/expected/step_gain_scope.py) が、生成器バージョンを `0.1.0` に固定したときの **1バイトも違ってはならない正解** である。初期の例は [初期設計の履歴（2026-11-07）](https://github.com/tetsuji16/simpylink/blob/9a7540431f099ae3e2ce573a5a2377490e0bf043/docs/architecture/04-python-codegen-and-runner.md) に残す。初期の例と現行生成コードを二重に維持しない。

[codegen_golden.rs](../../tests/integration/tests/codegen_golden.rs) の `goldens` は Step/Gain/Scope を含む8つのフィクスチャを全文比較する。生成器の機能追加または不具合修正で出力が変わる場合は、変更理由、影響範囲および既存モデルの数値・診断の回帰結果を確認し、同じ PR で必要なゴールデンを更新する。ゴールデンの更新だけを数値の正しさの根拠にしてはいけない。比較を部分一致に弱めない。M2 #25 の「#20 §3 と一致」はこのリビジョンごとの厳密一致を指し、異なる生成器リビジョン間の出力バイト列の一致は要求しない。

このファイルを実行した結果（`results.csv`）：
```text
time,Scope/1
0.0,0.0
0.5,0.0
1.0,6.0
1.5,6.0
2.0,6.0
```

## 4. 固定ランタイム

[runtime_format1.py](../../crates/sim_codegen_py/src/runtime_format1.py) が同一リビジョンの全モデルに共通の固定ランタイムである。`sim_codegen_py` は `include_str!("runtime_format1.py")` で埋め込み、**そのまま** 連結する（直前の空行2行を含む）。生成器の改訂に伴うランタイムの変更は同じリビジョンの全ゴールデンに反映する。

生成コード内の補助関数・内部データ構造は生成器の実装であり、別リビジョンから呼び出す外部 API として固定しない。CLI と結果契約の互換性を保つため、既存の呼び出しの互換な既定引数は可能な限り維持する。生成コードは単独実行可能であり、古い生成済みファイルを実行するために新しい simpylink のライブラリを必要としない。

固定ステップ（DES-07 §2.3、#159、#99、#281）：`FIXED_STEP` が `None` でなければ、`major_time_points()` が指定の固定刻み、または `AUTO_SPAN_STEP` の場合は区間を50分割した自動刻みを `"step"` 種別で加える（`is_output` は立てない）。時刻の同一性・明示刻みの整合・自動分割の丸めは DES-07 §2 の厳密な契約に従う。`simulate()` は `solve_ivp` の代わりに `fixed_step(fun, t, h, x, method)`（Butcher 表 `_TABLEAUS` を使う1ステップ）で区間を進める。`SOLVER == "discrete"` は積分しない。

Rust と Python の最短往復10進表記は同じ浮動小数点値でも丸めの同点で異なる場合がある。生成された `SCHEDULE_TIME_DECIMALS` に開始・終了・出力・固定刻み・離散レート・通常ブレークポイント・Transport Delayの遅延量のコンパイラ側10進表記を保持し、スケジューラはこれを優先する。古い生成コードのように対応表が無い場合は従来の `str(v)` を使う。

Transport Delay を含むモデルでは `major_time_points(exact=True)` が既存の3要素に正確な有理数時刻を加えた4要素を返す。既定の呼び出しは従来通り3要素。`simulate()` は現在区間の両端2件だけを遅延履歴へ共有し、終了・例外時にその一時コンテキストを消去する。

### 4.1 M3 #26 / #69 の受け入れ試験

[実行 E2E](../../tests/integration/tests/e2e.rs) の `basic_mvp` が #69 の数値・時刻・エラーを検証する。初期 Issue に記載された `e2e_mvp.rs` ではなくこのファイルが現行の試験である。Gain の未定義変数 `K` は現行のモデル入力検証で `E_INVALID_PARAM` として拒否する（初期 #69 の `E_PARAM_EVAL` に対し、現行試験ではモデル検証段階の診断 `E_INVALID_PARAM` を期待する。IR 下位変換の `E_PARAM_EVAL` 自体を廃止するわけではない）。エラーを成功に変更するのではなく、実行前に拒否する異常系の意味を保つ。設計上の期待値と許容誤差は #69 のまま、Sum の時刻 `[0, 1]` と、Step 時刻を `0.75` に変更した場合の出力時刻 `[0, 0.5, 1, 1.5, 2]`（`0.75` は出力点ではない）も検証する。

#26 の完了条件には #24 の完了と、現行コミットの Windows / Linux / macOS における #69 E2E を含む必須 CI の成功が必要。これは設計値と実際の生成コードの検証であり、ネイティブの Simulink 実機との比較ではない。

## 5. 結果ファイル（Python → Rust）

出力ディレクトリ `<out-dir>/` に2ファイル。

### 5.1 `results.csv`
- UTF-8、改行 `\n`、区切り `,`、引用符なし。
- 1行目ヘッダ：`time` + LOG_CHANNELS の name。列名は大文字・小文字を区別して一意とし、時刻列の正確な名前 `time` は予約する（#350）。既存の信号名の重複解消後、信号名が `time` の場合だけ、他の確定済みの信号名を変えずに最初の未使用の `time_2`, `time_3`, … を付与する。メタデータの SID・ポートは変更しない。
- 数値は Python `repr(float(v))`：`6.0`, `0.30000000000000004`, `nan`, `inf`, `-inf`。
- 行数 = 1 + num_samples。

### 5.2 `results.meta.json`
```json
{
  "format": "simpylink-results",
  "format_version": 1,
  "model": "step_gain_scope",
  "status": "ok",
  "error": null,
  "num_samples": 5,
  "channels": [
    {
      "name": "Scope/1",
      "block_sid": 3,
      "port": 1
    }
  ]
}
```
幅 n > 1 のベクトル信号（#164）は n 個のチャネルに展開する。名前は `"{既存名}({k})"`（k = 1..n、MATLAB と同じ 1 始まり）で、`"element": k` を持つ。例：`{"name": "Scope/1(2)", "block_sid": 3, "port": 1, "element": 2}`。幅 1 のチャネルは `element` キーを出さない（古い meta は `element` なしとして読む）。

失敗時：`"status": "error"`、`"error": "SimulationError: solver failed ..."`、`num_samples: 0`、CSV はヘッダ行のみ。

## 6. Runner プロトコル（Rust → Python 子プロセス）

| 項目 | 契約 |
|---|---|
| コマンド | `<python> [prefix_args...] -u <script.py> --out-dir <out_dir>`（`-u` で標準出力をバッファしない） |
| 作業ディレクトリ | `<out_dir>` |
| 環境変数 | `PYTHONIOENCODING=utf-8` を追加。他は継承 |
| stdout | `SIMPYLINK:START`、成功時 `SIMPYLINK:DONE samples=<n>`。その他の行はユーザー出力として GUI に表示 |
| stderr | 失敗時 `SIMPYLINK:ERROR <ExcType>: <msg>` + Python traceback |
| 終了コード | 0 成功、1 シミュレーション失敗、2 引数エラー（argparse）、その他 = 異常終了 |
| 停止 | Rust 側から `Child::kill()`。停止後は結果ファイルを読まない（status = Stopped） |
| 成功判定 | 終了コード 0 **かつ** `results.meta.json` の status == "ok" **かつ** CSV 行数 == 1+num_samples |

### 6.1 Python の探索順（`discover_python`）
1. `RunnerConfig.python` が Some → そのパス
2. 環境変数 `SIMPYLINK_PYTHON`
3. Windows：`py -3`（program=`py`, prefix_args=[`-3`]）→ `python` → `python3`
4. Linux/macOS：`python3` → `python`
各候補で `<cand> -c "import sys; print('%d.%d.%d' % sys.version_info[:3])"` を実行し、3.10 以上の最初の候補を採用。

### 6.2 環境確認（`check_environment`）
`<python> -c "import numpy, scipy; print(numpy.__version__); print(scipy.__version__)"` を実行し、`EnvReport { python_version, numpy_version: Option<String>, scipy_version: Option<String> }` を返す。import 失敗時は `RunnerError::MissingPackage { name, hint: "python -m pip install numpy scipy" }`。

## 7. Rust 側型（`sim_runner`、確定）
```rust
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent { Started, Stdout(String), Stderr(String), Finished(RunOutcome) }
#[derive(Debug, Clone, PartialEq)]
pub enum RunStatus { Succeeded, Failed { exit_code: Option<i32>, message: String }, Stopped, TimedOut }
#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome { pub status: RunStatus, pub stdout: Vec<String>, pub stderr: Vec<String>, pub elapsed: std::time::Duration }
#[derive(Debug, Clone, PartialEq)]
pub struct Channel { pub name: String, pub block_sid: u32, pub port: u32, pub element: Option<u32>, pub values: Vec<f64> }
#[derive(Debug, Clone, PartialEq)]
pub struct SimResults { pub model: String, pub time: Vec<f64>, pub channels: Vec<Channel> }
#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    #[error("Python 3.10+ was not found (tried: {tried:?}). Set SIMPYLINK_PYTHON or choose Python in Settings.")] PythonNotFound { tried: Vec<String> },
    #[error("Python package '{name}' is missing. Install with: {hint}")] MissingPackage { name: String, hint: String },
    #[error("failed to start Python: {0}")] Spawn(String),
    #[error("I/O error: {0}")] Io(#[from] std::io::Error),
}
#[derive(Debug, thiserror::Error)]
pub enum ResultsError {
    #[error("results file missing: {0}")] Missing(String),
    #[error("invalid results.meta.json: {0}")] Meta(String),
    #[error("invalid results.csv at line {line}: {message}")] Csv { line: usize, message: String },
    #[error("simulation reported error: {0}")] Reported(String),
}
```

## 8. 一時ファイル配置（GUI の Run）
`<OS一時ディレクトリ>/simpylink/<model_name>-<pid>-<連番>/` に `<model_name>.py` と結果を置く。GUI 終了時に削除しない（ユーザーがデバッグ可能）。CLI `run` はユーザー指定 `--out-dir`。


---
_Generated by [Claude Code](https://claude.ai/code)_
