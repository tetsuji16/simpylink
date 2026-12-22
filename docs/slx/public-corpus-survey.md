# Public SLX corpus survey

## Baseline reference

The issue #143 investigation measured 226 files from 90 public repositories. The first values below were recorded against commit `6745130` before the follow-up fixes. A new run against this PR branch follows.

| Embedded release label | Files |
|---|---:|
| R2026b | 18 |
| R2026a | 30 |
| R2025b | 28 |
| R2025a | 27 |
| R2024b | 38 |
| R2024a | 11 |
| R2023b | 11 |
| Through R2023a | 58 |
| R2027a label (MathWorks test fixtures) | 5 |

| Measure | Baseline |
|---|---:|
| Read successfully | 222 / 226 |
| Files with no unsupported blocks | 16 |
| Compile successfully | 9 |
| `<P ` occurrences before export | 219,574 |
| `<P ` occurrences after export | 69,010 |
| Parts with `_rels` lost | 110 |
| `E_PORT_OUT_OF_RANGE` | 202 files |
| `E_DUPLICATE_SID` | 65 files |
| `E_INVALID_PARAM` | 91 files |
| R2026b files with numeric StopTime not imported | 9 / 9 |
| `<PortCounts>` / `<Mask>` / `<PortProperties>` before vs after export | 8,971 → 0 |

The four read failures consisted of two `<Library>` roots and two test files without `[Content_Types].xml`. The values are issue-provided baseline observations; the survey harness can produce a new report with the corpus and current code. No Simulink R2026b installation was used, so compatibility with that release is **未検証**.

Most frequently unsupported block types by file count in the baseline (the investigation comment supplied the first 15):

| BlockType | Files |
|---|---:|
| Reference | 142 |
| Demux | 104 |
| Terminator | 85 |
| S-Function | 80 |
| Mux | 69 |
| ToWorkspace | 64 |
| From | 53 |
| Goto | 52 |
| Display | 49 |
| FromWorkspace | 30 |
| ZeroOrderHold | 29 |
| DataTypeConversion | 26 |
| Math | 23 |
| PMIOPort | 21 |
| Trigonometry | 20 |

## Current survey run

The harness was run in WSL Ubuntu against all 226 downloaded files on 2026-11-10. Results are per readable model; the seven rejected files are excluded from validation and round-trip totals.

| Measure | Current run |
|---|---:|
| Read successfully | 219 / 226 |
| Rejected library roots | 5 |
| Rejected files without `[Content_Types].xml` | 2 |
| Files with no unsupported blocks | 24 |
| Compile successfully | 9 |
| Files with `E_UNKNOWN_BLOCK_TYPE` | 202 |
| Files with `E_PORT_OUT_OF_RANGE` | 151 |
| Files with `E_INVALID_PARAM` | 114 |
| System `<P ` occurrences before / after no-change export | 218,177 / 218,177 |
| Parts lost on no-change export | 0 |
| Readable files with every part unchanged | 219 / 219 |
| Readable files that re-import to the same Model | 219 / 219 |

The five rejected library roots are `CALM-Dataset/ride-models-matlab`, `mathworks/Simulink_Botnroll`, two libraries in `mathworks/simulink-cache-jenkins-workflow`, and `sopreigj/simulink-snapshot-edit`. The two files without `[Content_Types].xml` are the `caseRefs.slx` and `selfContained.slx` test fixtures from `mathworks/data-explorer-view`.

The report's exact embedded-version counts:

| Version | Files | Version | Files |
|---|---:|---|---:|
| R2027a label (test fixtures) | 5 | R2026b | 18 |
| R2026a | 30 | R2025b | 28 |
| R2025a | 27 | R2024b | 38 |
| R2024a | 11 | R2023b | 11 |
| R2023a | 7 | R2022b | 6 |
| R2022a | 12 | R2021b | 1 |
| R2021a | 5 | R2020b | 1 |
| R2020a | 1 | R2019b | 5 |
| R2019a | 2 | R2018b | 4 |
| R2018a | 5 | R2016b | 1 |
| R2014a | 3 | R2013b | 1 |
| R2013a | 2 | No embedded version (`?`) | 2 |

Top 30 unsupported types by number of readable files containing the type:

| Type | Files | Type | Files | Type | Files |
|---|---:|---|---:|---|---:|
| Demux | 103 | Terminator | 84 | S-Function | 78 |
| Mux | 68 | ToWorkspace | 64 | From | 53 |
| Goto | 52 | Display | 49 | ZeroOrderHold | 29 |
| FromWorkspace | 29 | Reference: Solver Configuration | 28 | Reference: Simulink-PS Converter | 27 |
| DataTypeConversion | 26 | Reference: PS-Simulink Converter | 25 | Math | 23 |
| PMIOPort | 21 | Trigonometry | 20 | Reference: Series RLC Branch | 17 |
| DiscretePulseGenerator | 17 | Logic | 16 | Reference: Electrical Reference | 15 |
| BusCreator | 14 | Reference: Voltage Measurement | 14 | BusSelector | 13 |
| RelationalOperator | 13 | Reference: powergui | 12 | Reference: Compare To Constant | 12 |
| Reference: Diode | 12 | Reference: Voltage Sensor | 12 | Reference: Current Sensor | 11 |

The detailed per-file output is generated as JSON by `slx_survey`; it is intentionally not committed because it contains local cache filenames. The reference names above abbreviate their full `SourceBlock` paths. No Simulink R2026b installation was used, so compatibility remains **未検証**.

Run `python tests/slx_corpus/fetch.py` and `cargo run -p sim_app --example slx_survey --release -- tests/slx_corpus/cache > report.json` to reproduce the per-file measurements.

## 2026-12-21 re-measurement on 9c27153 (#258, #259)

These values are appended to the existing 2026-11-10 record and do not replace it.
No Simulink R2026b installation was used, so these results remain **未検証**
against Simulink.

### Corpus availability and baseline difference

The manifest contains 226 files. SHA-256 verification found 215 files matching the
manifest; 11 could not be fetched with the manifest hash:

- `thiagomtavolara/controle-tempo-real-freertos-simulink`: 3 files exist upstream at a
different commit (SHA-256 differs), so they were not used.
- `ACE-Lab-Education/ACE-Lab`: 3 files; raw URL returns HTTP 404.
- `eungyun-im/automotive-sw-qa`: `matlab/aeb_model.slx`; HTTP 404.
- `ksugahar/radia-optuna`: `matlab/radia_optuna_teaching.slx`; repository/file renamed
  and no file matches the manifest SHA-256.
- `raphateixeira/ConversoresPotencia`: 3 VSI files; renamed repository has no matching
  `.slx`.

Of the 215 matched files, 208 are readable; the same 7 files are rejected as before
(5 library roots, 2 without `[Content_Types].xml`). All 208 readable files have 0
changed parts, 0 lost parts, `P_before = P_after = 212190`, and re-import to the same
Model. The issue baseline is 219 readable / 13 compile-ok / 11 completed (9 with
signals, 2 with zero channels) / 2 simulate failures; the missing 11 files account
for the difference in denominators. After the #258 width fix, all 12 available
compile-ok files complete with 501 samples. The sorted list is:

| # | File (abbreviated) | MCP simulate result |
|---:|---|---|
| 1 | `ChrisTekam__thermobox--simulation_thermobox_Open_Loop.slx` | OK, 2 channels: `Temp. (°C) vs. Time (s)/1`, `temp` |
| 2 | `adefauzann__pid-control-simulink--models_lab1_p_modified.slx` | OK, 5 channels: `Scope/1(1)`, `Scope/1(2)`, `Display(1)`, `Display(2)`, `Display1` |
| 3 | `adefauzann__pid-control-simulink--models_lab2_integral.slx` | OK, 4 channels: `Scope/1(1)`, `Scope/1(2)`, `Display`, `Display1` |
| 4 | `alawful__signals-and-systems-labs--ca6-signals-and-simulink_P1.slx` | OK, `Scope/1` |
| 5 | `mathworks__data-explorer-core--test_fixtures_active-config_acs_ref.slx` | OK, `O` |
| 6 | `mathworks__data-explorer-core--test_fixtures_active-config_acs_ref_R2013b.slx` | OK, `O` |
| 7 | `mathworks__data-explorer-core--test_fixtures_active-config_acs_ref_R2018a.slx` | OK, `O` |
| 8 | `mathworks__data-explorer-view--test-integration_fixtures_sparse_sparse_ws.slx` | OK, **0 channels** |
| 9 | `mathworks__data-explorer-vscode--demo-workspace_sub.slx` | OK, `Out1` |
| 10 | `mheng-proj__Electrical-Simulink-Modelling--Electrical_signal.slx` | OK, `Scope/1`, `Scope/2` |
| 11 | `sopreigj__simulink-snapshot-edit--test_fixtures_fid_toy.slx` | OK, `Sc/1` |
| 12 | `sopreigj__simulink-snapshot-edit--test_models_ToyBasic.slx` | OK, `sc1/1` |

## #258 — PID model log shape mismatch

Inputs: `adefauzann/pid-control-simulink` `models/lab1_p_modified.slx` and
`models/lab2_integral.slx`, MCP `simulate` with `max_points=2`, `timeout_s=30`.
Before the fix, both reproduced the same error:

```text
ValueError: setting an array element with a sequence. The requested array has an
inhomogeneous shape after 2 dimensions. The detected shape was (501, 3) +
inhomogeneous part.
```

Reproduction (set `SIMPYLINK_PYTHON` to the absolute virtualenv interpreter; do not
resolve its symlink):

```sh
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"simulate","arguments":{"model_path":"/absolute/path/models/lab1_p_modified.slx","max_points":2,"timeout_s":30}}}' | target/release/simpylink mcp
```

### Where the shape changed before the fix

1. **SLX and imported model:** both files import with no unsupported blocks. `lab1`
   has `Mux` SID 8 with `Inputs=2`, a feedback loop containing `TransferFcn` SID 7,
   `Scope` SID 9 from the Mux, `Display` SID 10 from the Mux, and `Display1` SID 11
   from `Step` SID 1. `lab2` has the same topology around `Mux` SID 4, `TransferFcn`
   SID 11, `Scope` SID 8, `Display` SID 9 from `TransferFcn` SID 11, and `Display1`
   SID 10 from `Step` SID 1. The imported JSON keeps `Mux.Inputs="2"` and the
   connections correctly; no width information is lost in SLX import.
2. **IR width propagation:** in both models the feedback cycle is
   `Sum -> Gain/TransferFcn -> Sum` with the Mux tapping the loop. `lab1` has
   `signals[5]` (`mux_8`) width 1 and `Mux` kind widths `[1, 1]`; `lab2` has the same
   pattern for `mux_4`. `Scope` and `Display` block widths are 1, and IR logs are the
   unexpanded three channels `Scope/1`, `Display`, `Display1` with `element=None`.
   The first divergence is in `crates/sim_ir/src/width.rs`: `propagate_widths` seeds
   only state blocks (`Integrator`, `UnitDelay`, `DiscreteIntegrator`,
   `TransportDelay`) before its fixed-point loop. A feedback loop whose loop contains
   a scalar-output `TransferFcn` never resolves, and the final fallback
   `or_insert(1)` gives the Mux output width 1. At runtime the Mux concatenates two
   values and returns a length-2 array.
3. **Generated Python:** `LOG_CHANNELS` has 3 entries without `element` keys.
   `lab1` `log_values(y)` returns `[y["mux_8"], y["mux_8"], y["step_1"]]` where
   `mux_8 = np.concatenate([np.atleast_1d(step_1), np.atleast_1d(transfer_fcn_7)])`
   has shape `(2,)` and `step_1` is scalar. `lab2` returns
   `[y["mux_4"], y["transfer_fcn_11"], y["step_1"]]`; here only the first channel
   is an array of length 2. Each time row therefore mixes arrays and scalars.
4. **Runtime:** `crates/sim_codegen_py/src/runtime_format1.py` executes
   `np.array(times, dtype=float), np.array(rows, dtype=float).reshape(len(times), len(LOG_CHANNELS))`.
   NumPy cannot build a numeric 2-D array from the `(501, 3)` rows with an
   inhomogeneous array column, producing the error above. No column data was read or
   truncated before the failure.

### Minimal reproduction before the fix

A synthetic 5-block model (`stop_time=1`, `output_step=0.5`) with `Step -> Sum ->
TransferFcn`, negative feedback `TransferFcn -> Sum`, and `Step -> Mux`, `TransferFcn
-> Mux`, `Mux -> Scope` compiled to `LOG_CHANNELS = [{"name": "Scope/1", ...}]`
with `mux_4` width 1 but runtime length 2. `simpylink run` failed at the same
reshape line with:

```text
ValueError: cannot reshape array of size 6 into shape (3,1)
```

Adding a scalar logged channel to the minimal model gave the mixed
`(time, 3) + inhomogeneous` failure seen in the PID models. The regression test now
in the repository is synthetic and does not redistribute any corpus sample.

### Fix and verification

The width propagation now seeds the scalar-only outputs of `TransferFcn`,
`StateSpace` and `PID Controller` to width 1 before the fixed-point loop, in addition
to state blocks. A feedback loop that contains one of these blocks can then resolve
all output widths without waiting for its own input width. `Mux` outputs width 2 and
`push_logs` expands every sink channel to `name(1)`, `name(2)` with element indices.
`log_values` returns scalar floats so every time row has the same number of scalar
columns as `LOG_CHANNELS`. Vector inputs to these scalar-only blocks are still
rejected at compile time.

Regression coverage was added with the fix in the same change:

- `tests/integration/tests/e2e_log_shape.rs`:
  `feedback_loop_transfer_fcn_keeps_mux_and_log_widths` reproduces the five-channel
  PID shape with Step, Sum, TransferFcn, Mux, Scope, Display and Display1, and checks
  the channel metadata and returned scalar values.
- `crates/sim_ir/tests/width.rs`:
  `feedback_width_comes_from_a_scalar_only_block` checks the resolved widths of the
  feedback loop and Mux.
- The existing scalar, width-1, width-2 and mixed-width tests remain in
  `tests/integration/tests/e2e_log_shape.rs`.

After the fix, MCP `simulate` on the two PID files returns 5 and 4 channels with 501
samples each and no diagnostics; every returned column is a scalar per time point.
The available corpus re-measurement still has 12 compile-ok files, and all 12 complete
(11 with signals, 1 with zero channels). The missing 13th compile-ok file remains among
the 11 unavailable manifest entries.

## #259 — Zero-channel compile-ok files

MCP `simulate` (`max_points=2`, `timeout_s=30`) on the available sorted compile-ok
list gives:

| Current position | File | Original model logging | Imported model | IR logs | Generated `LOG_CHANNELS` | MCP channels |
|---:|---|---|---|---|---|---|
| 1 | ChrisTekam thermobox `Open_Loop.slx` | `Scope` named `Temp. (°C) vs. Time (s)`, `To Workspace` variable `temp` | Same 2 sinks; 7 blocks | 2 logs | 2 entries | 2: `Temp. (°C) vs. Time (s)/1`, `temp`; 501 samples |
| 9 | MathWorks `demo-workspace_sub.slx` | Constant `K` -> Outport `Out1`; no Scope/To Workspace/config logging | 2 blocks; `Outport` imported | 1 log (`Out1`) | 1 entry | 1: `Out1` (value 1.0 at returned points); 501 samples |
| 8 (zero-channel) | MathWorks `sparse_ws.slx` | `system_root.xml` has only `ReportName`; 0 blocks, 0 lines, no Scope/To Workspace/signal logging | 0 blocks | 0 logs | `[]` | 0 channels; 501 samples |

`sparse_ws.slx` is a Data Explorer sparse-workspace test fixture whose original root
system has no blocks or recording target. Imported model, IR, generated Python and MCP
all agree on zero channels; there is no conversion loss. Its import report warns that
`modelWorkspace.mxarray` is not imported and is preserved as-is, which does not affect
channel count.

For the baseline's two zero-channel files, only `sparse_ws.slx` is available with a
matching manifest hash. The second baseline zero-channel file is among the 11
unavailable entries above; its original settings and expected channel count cannot be
verified. The baseline 13 compile-ok / 11 completed / 9 signals counts imply that one
unavailable compile-ok file completed with zero channels, but its identity remains
unverified. Therefore the current 12-file order is reported above rather than
substituting a different upstream file.
