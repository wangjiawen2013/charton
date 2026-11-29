# Releasing

Three crates ship as one release:

| Crate | Binary | Consumer |
|---|---|---|
| `charton` | — | Rust users, crates.io |
| `charton-cli` | `charton` | shell, MCP clients |
| `nu_plugin_charton` | `nu_plugin_charton` | Nushell |

They share one version, one tag and one GitHub Release. **cargo-dist builds and
uploads the binaries; `cargo publish` is done by hand.**

## Versioning

- **One version for all three.** It lives in `[workspace.package] version` in the
  root `Cargo.toml`; the other two crates inherit it with
  `version.workspace = true`. Bumping a release is a one-line edit.
- **The tag is `vX.Y.Z`** — no crate prefix. One tag announces every dist-able
  package, so both binaries land in the same GitHub Release.
  Do not tag `charton-vX.Y.Z` or `nu_plugin_charton-vX.Y.Z`: cargo-dist reads
  `<package>-v<version>` as "release only that package", and `charton` has no
  binaries, so the workflow fails. (Tags from before cargo-dist, such as
  `charton-v0.9.1`, stay as they are; the changelog keeps their links.)
- **The front-ends depend on the `0.9` line, not on an exact patch**
  (`charton = { path = "..", version = "0.9" }`). A library patch does not
  invalidate a released CLI or plugin. A library *minor* is breaking for `0.x`,
  so it needs the requirement raised in both front-ends and a release of all
  three.
- **The Nushell target is not part of the version number.** It is pinned in
  `nu_plugin_charton/Cargo.toml` (`nu-plugin = "0.117"`) and tabulated in
  `nu_plugin_charton/README.md` → Compatibility. A Nushell minor release means
  bumping both of those.
- **The split comes at `charton` 1.0.** Then the plugin gets its own tag and
  version line (`nu_plugin_charton-vX.Y.Z`, cargo-dist's independent versioning),
  so a Nushell release no longer forces a library release. Until then, lockstep
  is cheaper than two release trains and one compatibility matrix per crate.

## The pipeline

`dist-workspace.toml` is the config; `.github/workflows/release.yml` is generated
from it. Edit the former, then:

```sh
cargo install cargo-dist --version 0.34.0   # once, if `cargo dist` is missing
cargo dist generate                         # rewrites release.yml
cargo dist plan                             # what a tag would ship
```

`cargo dist plan` must list exactly three targets —
`x86_64-unknown-linux-musl`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` —
and five artifacts per app: one archive per target (with `.sha256`), an
`-installer.sh`, an `-installer.ps1`, a `source.tar.gz`, and `sha256.sum`.
Adding a platform is one line in `[dist] targets` (then `cargo dist generate`):
`aarch64-unknown-linux-gnu` and `x86_64-apple-darwin` are the likely next two.

The workflow also runs `dist plan` on pull requests, so a broken config surfaces
before a tag is pushed.

## Checklist

1. **Bump the version** in `[workspace.package]` (root `Cargo.toml`) and run
   `cargo update --workspace` so `Cargo.lock` agrees.
2. **Rename the changelog sections.** In `CHANGELOG.md`, turn
   `## [Unreleased]` into `## [X.Y.Z] - YYYY-MM-DD`, add a fresh empty
   `## [Unreleased]` above it, and add the link reference at the bottom
   (`[X.Y.Z]: https://github.com/wangjiawen2013/charton/releases/tag/vX.Y.Z`).
   Do the same in `nu_plugin_charton/CHANGELOG.md`.
3. **If the Nushell line moved:** bump `nu-plugin` / `nu-protocol` in
   `nu_plugin_charton/Cargo.toml`, fix whatever the compiler points at, and
   update the compatibility table in `nu_plugin_charton/README.md`
   (plus the "targets Nushell 0.117" sentences in `README.md`, `README_zh.md`
   and the plugin docs chapter).
4. **Verify locally:** `cargo dist plan`, then the tests CI runs —
   `cargo test --lib --tests`, `cargo test --features spec --test spec_parse
   --test spec_schema --test spec_corpus --test spec_lower`,
   `cargo test -p charton-cli`, `cargo test -p nu_plugin_charton`.
   `cargo dist build --artifacts=global` writes the installer scripts to
   `target/distrib/` without building binaries, which is the fast way to check
   wording you changed in the READMEs.
5. **Merge `dev` into `main`.**
6. **Publish to crates.io, library first** (the other two depend on it):
   ```sh
   cargo publish -p charton
   cargo publish -p charton-cli
   cargo publish -p nu_plugin_charton
   ```
7. **Tag and push:**
   ```sh
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```
   The tag triggers `release.yml`: it builds the three targets on
   `ubuntu-22.04` (with `musl-tools`), `windows-2022` and `macos-15`, then
   creates the GitHub Release with the archives, checksums and installers. The
   release body comes from the `## [X.Y.Z]` section of `CHANGELOG.md`, so step 2
   is what users read there.
8. **Check the release page**: both apps' assets are attached, and
   `https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.sh`
   (and the `nu_plugin_charton` one) resolve — the READMEs point at that URL.

## Known edges

- **The releases are unsigned.** Windows shows a SmartScreen warning and macOS
  quarantines the downloaded binary; the READMEs do not currently mention it.
  Signing needs an Apple Developer account (`codesign` + `notarytool`) and a
  Windows certificate; cargo-dist supports both, but neither is configured.
- **Only Linux x64 / Windows x64 / macOS arm64 are built.** Intel macOS and
  Linux arm64 users fall back to `cargo install`.
- **`nu_plugin_charton` cannot be "just run".** The installer only puts the
  binary on `PATH`; `plugin add` is still required, and a Nushell minor upgrade
  needs a plugin built for it.
- **The plugin's protocol check is Nushell's, not ours.** A mismatch fails at
  `plugin add`, with the versions in the message.
