# Changelog

All notable changes to simpylink are listed here. Versions follow the
`[workspace.package] version` in `Cargo.toml`.

## Unreleased

## 0.4.1 - 2026-12-15

### Fixed
- The Linux archive is built on Ubuntu 22.04 and runs with glibc 2.35 or later.
  The 0.4.0 Linux archive was built on Ubuntu 26.04, needed glibc 2.43 and did not
  start on Ubuntu 24.04, Debian 12 or 13 and other current distributions.
- The Windows binary links the C runtime statically, so it starts without the
  Visual C++ Redistributable.

### Changed
- The release tag is created by GitHub Actions when a version bump reaches
  `main` (`tag-release.yml`), and the release notes are taken from this file.
- The release smoke test checks the glibc requirement and runs a simulation from
  the packaged Linux binary.

## 0.4.0 - 2026-12-15

First release published on GitHub Releases, with archives for Linux, Windows and
macOS (Intel and Apple silicon). It also contains everything listed under 0.3.0,
which was never published. Python 3.10+ with NumPy and SciPy is still installed
separately.

### Added
- `simpylink mcp`: a Model Context Protocol server over stdio with tools to list
  blocks, validate, generate Python, simulate, and import or export SLX (#231).
- Relay block (Discontinuities) with hysteresis between OnSwitchValue and
  OffSwitchValue; the mode changes only at major time steps (#236).
- Transport Delay block (Continuous): the input is recorded at major time steps
  and interpolated linearly, so it works with variable-step solvers (#237).
- A performance benchmark for code generation and simulation (#102).

### Changed
- Every public item has a doc comment and `missing_docs` is checked (#211).
- The release workflow also builds the four archives on pull requests that change
  the version, the dependencies or the workflow; it publishes only from a tag.

### Security
- serde_json updated to 1.0.157 for RUSTSEC-2026-0649, -0650 and -0659; yanked
  serde and owned_ttf_parser versions replaced (#240).

## 0.3.0 - 2026-12-05

Version set in `Cargo.toml`; it was not tagged and no archives were published.
Everything listed here is included in 0.4.0.

### Added
- Model variables: parameters and sample times may use variables (#155); the
  generated Python has a Model variables section (#156); a Model Variables dialog
  with undo (#157); variables are imported from `.m` scripts and SLX callbacks (#158).
- Fixed-step solver settings are read from and written to SLX, with a Fixed-step
  size field (#160).
- Vector signals: NumPy code generation (#162), Mux and Demux (#163), and logging of
  every vector element (#164).
- Zero-crossing detection for variable-step solvers, switchable in Model Settings (#165).
- New blocks: Pulse Generator and Ramp (#171); Display, To Workspace and Data Type
  Conversion (#172); 1-D Lookup Table (#173); Delay and Discrete Transfer Fcn (#174).
- Atomic subsystems are simulated as virtual ones with a warning; conditionally
  executed subsystems are reported as unsupported (#175).
- SLX: line bend points and branch taps are read and written (#176); new SLX files
  use the XML package layout (#177); the import report lists what is kept unchanged
  under `[Preserved]` (#178).
- Commented-out (`on`) and commented-through (`through`) blocks are honoured, drawn
  faded and toggled with Ctrl+Shift+X / Ctrl+Shift+Y (#179).
- Release workflow for tagged builds on four platforms (#180); RustSec / bans checks
  and an MSRV job in CI (#210).

### Fixed
- The runner kills the whole child process tree on stop, drop and timeout (#206),
  and the GUI notices a runner that vanished, caps the run log and removes old run
  directories (#215).
- `^` is left-associative as in MATLAB and overflowing numbers are rejected (#200).
- Panics in `sim_core`, `sim_ir` and `sim_codegen_py` were replaced by diagnostics (#199, #204).
- Integral-only PID controllers no longer count as direct feedthrough (#205).
- The save-changes dialog is modal and names the pending action (#213).

### Performance
- Scope series are cached and decimated to visible min/max points (#214).
- Line routes are cached per model revision (#216).

### Known limitations
- Zero-crossing detection covers scalar signals only.
- SLX files written from scratch have not yet been opened in Simulink (#90).
- Lookup tables given as MATLAB expressions such as `tanh([-5:5])` cannot be evaluated.
- Binaries are not code-signed or notarized.
