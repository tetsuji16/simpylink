# Performance benchmark (#102)

`tests/integration/tests/performance.rs` builds a synthetic model with
1,000 signal lines and measures the four stages that matter for interactive
use:

| Stage | What is measured | Goal | Regression guard |
|---|---|---|---|
| GUI frame | One headless `egui` frame of the canvas with cached routes | 16 ms (60 fps) | 500 ms |
| Compile | `sim_ir::compile` | 100 ms | 5 s |
| Generate | `sim_codegen_py::generate` | 100 ms | 5 s |
| Run | Generated Python, including interpreter start-up | 5 s | 120 s |

The model is a Constant feeding a chain of 998 Gain blocks and a two-input
Scope (1,000 blocks, 1,000 lines). The blocks are placed in a snake layout so
that the route calculation is also exercised.

## Method

- Compile and generate use the median of five runs after two warm-up runs.
- The GUI frame uses the median of five frames after two warm-up frames. Both
  the cached path (the normal application path) and the uncached path (routes
  recomputed every frame) are reported.
- The Python run is one end-to-end run with the generated file.
- The goals are the targets; the guards are deliberately loose so that a busy
  CI runner does not fail on noise. A guard failure means an order-of-magnitude
  regression.

`criterion` is not used: the benchmark runs inside `cargo test` on the three CI
operating systems, and a test needs no extra dependency or separate CI job.

## Running

```
cargo test -p sim_integration --test performance -- --nocapture
```

The numbers are printed to stdout:

```
compile: 29.10 ms (goal 100.00 ms)
generate: 3.18 ms (goal 100.00 ms)
gui frame (cached routes): 8.29 ms (goal 16.00 ms)
gui frame (routes recomputed): 20.74 ms (goal 16.00 ms)
python run: 875.03 ms (goal 5000.00 ms)
```

These are reference values from a Windows desktop, not Simulink R2026b
measurements. The benchmark checks simpylink's own regression behaviour.
