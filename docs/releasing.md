# Releasing simpylink

Releases are built by `.github/workflows/release.yml` (#180).

## Steps

1. Update `version` under `[workspace.package]` in the root `Cargo.toml`, run
   `cargo build` so `Cargo.lock` follows, and add a section to `CHANGELOG.md`.
2. Merge the change into `main` and wait for CI to pass.
3. Tag the merge commit and push the tag:

   ```bash
   git tag -a v0.4.0 -m "simpylink v0.4.0"
   git push origin v0.4.0
   ```

4. The `release` workflow then:
   - fails at once if the tag is not `v` + the `Cargo.toml` version;
   - generates `THIRD_PARTY_LICENSES.html` with `cargo-about` (`about.toml`,
     `about.hbs`; the accepted licenses mirror `deny.toml`);
   - builds `simpylink` with `cargo build --release -p sim_app --locked` on four runners;
   - packs the binary with `README.md`, `LICENSE` and `THIRD_PARTY_LICENSES.html`;
   - runs `simpylink check-python` from the unpacked Linux archive;
   - creates the GitHub Release with all archives and `SHA256SUMS`. A tag with a
     `-` (for example `v0.4.0-rc.1`) is marked as a pre-release.

## Archives

| Runner | Target | File |
|---|---|---|
| ubuntu-latest | x86_64-unknown-linux-gnu | `simpylink-vX.Y.Z-x86_64-linux.tar.gz` |
| windows-latest | x86_64-pc-windows-msvc | `simpylink-vX.Y.Z-x86_64-windows.zip` |
| macos-latest | aarch64-apple-darwin | `simpylink-vX.Y.Z-aarch64-macos.tar.gz` |
| macos-15-intel | x86_64-apple-darwin | `simpylink-vX.Y.Z-x86_64-macos.tar.gz` |

The issue asked for `macos-13`; GitHub retired that image in December 2025, so its
successor `macos-15-intel` builds the Intel macOS archive.

## Trying the workflow without a release

A pull request that changes `Cargo.toml`, `Cargo.lock`, `about.toml`, `about.hbs`
or the workflow itself runs the workflow automatically, so the version bump PR
already shows whether all four archives build. You can also run it from the
Actions tab (`workflow_dispatch`). Without a tag it builds and uploads the
archives as workflow artifacts (named with the version and the short commit hash)
and skips the Release.

## Not included

- Python is not bundled (DES-07 §8): users install Python 3.10+, NumPy and SciPy.
- Binaries are not code-signed or notarized.
- No crates.io publishing: every workspace crate is `publish = false`.
