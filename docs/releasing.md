# Releasing iGit

The provisional source/publishing repository is `funelk/igit`. This change does not create that repository, change the local origin, publish a crate/release, or submit package-manager PRs.

## Identity and readiness

| Surface | Current/proposed value | Readiness |
|---|---|---|
| Product | iGit | Local branding updated |
| Cargo package / Rust crate / executable | igit | Local build identity updated; crates.io availability/ownership unverified |
| GitHub | funelk/igit | Provisional metadata and release destination; ownership/access must be confirmed |
| Version | Cargo.toml currently retains the inherited 0.44.0 | Choose the first fork release version deliberately; no version reset is implied |
| Homebrew | Proposed funelk/homebrew-tap, Formula/igit.rb | Tap and formula must be created; name availability unverified |
| WinGet | Proposed funelk.iGit | Confirm identifier availability and publisher information before submission |
| Scoop | Dedicated bucket, e.g. funelk/scoop-bucket | Optional; requires an owned bucket and tested manifest |
| Nix | Local igit/default flake output | Flake adapted; no owned Cachix cache assumed |

Keep `altsem/gitu` attribution, license and historical changelog entries. Do not relabel upstream packaging badges as evidence of this fork's availability. If the publishing owner changes, update Cargo metadata, README, workflow repository guard, package metadata and this runbook together.

## Implemented release preparation

```text
Reviewed source + Cargo version + existing matching vVERSION tag
  -> native tests/builds and a musl cross-build
  -> root-level executable + license/README + native completions
  -> per-target archive and SHA-256 sidecar
  -> uploaded CI artifacts
  -> combined SHA256SUMS verification
  -> GitHub Draft Release, gated by the release environment
  -> maintainer verifies artifacts and publishes the draft
  -> separate package-manager updates
```

`.github/workflows/build-artifacts.yml` is reusable and manually callable with `release_tag`. `.github/workflows/release.yml` triggers on version-tag pushes or explicit dispatch with an existing tag. The packaging script requires that tag to equal `v` plus Cargo.toml's version. Only the `funelk/igit` repository can execute the Draft Release job. Configure the `release` environment and any desired reviewer policy in that repository.

The pipeline does not automatically publish to crates.io or modify Homebrew/WinGet/Scoop repositories. The inherited unconditional Cargo publishing workflow was replaced with draft preparation so registry identity is resolved separately.

| Target | Archive |
|---|---|
| aarch64-apple-darwin | igit-vVERSION-aarch64-apple-darwin.tar.gz |
| x86_64-apple-darwin | igit-vVERSION-x86_64-apple-darwin.tar.gz |
| x86_64-pc-windows-msvc | igit-vVERSION-x86_64-pc-windows-msvc.zip |
| x86_64-unknown-linux-gnu | igit-vVERSION-x86_64-unknown-linux-gnu.tar.gz |
| x86_64-unknown-linux-musl | igit-vVERSION-x86_64-unknown-linux-musl.tar.gz |

Windows ZIPs contain `igit.exe`, not an extensionless binary. Native packaging checks `--version` and generates completions without opening a repository. The musl build is cross-compiled and does not receive a native smoke-test claim. Archives are not claimed bit-for-bit reproducible, signed or notarized. Audit platform dependencies and minimum OS/libc versions before declaring support.

## Preparing the first release

1. Confirm access to the publishing repository and select the first fork version. The working directory name can remain `gitu`; it is not the Cargo identity.
2. Ensure the release commit contains every required source, snapshot and script, including previously untracked files. Keep the lockfile committed. Run `cargo test --locked`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo fmt --all -- --check`.
3. Build and inspect `igit --help`, `igit --version`, shell completions and a real repository session. Exercise Windows and Linux runtime behavior on those platforms. Successful macOS checks are not cross-platform validation.
4. Review the release notes and license. The inherited changelog describes upstream history; do not publish its latest entry as if it described this fork's full change set.
5. Create and push the reviewed `vVERSION` tag to the actual publishing repository, or dispatch release preparation against an existing matching tag. `bump.sh` remains a local commit/tag helper; inspect it and the resulting diff before using it.
6. Inspect every CI job and archive, verify SHA256SUMS, and install/test the extracted executable. The workflow creates a draft and is not idempotent for an already existing release; use a deliberate rerun/update strategy rather than replacing immutable assets silently.
7. Publish the reviewed draft, then submit independently reviewed distribution metadata using its immutable asset URLs and actual checksums.

To exercise the local packager after a native release build, pass your real target triple, matching tag, built binary and an output directory to `python3 scripts/package-release.py`. It packages only; it does not build, tag or upload anything.

## Homebrew: start with an owned tap

Create an owned `homebrew-tap` repository using [the tap guide](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap), then confirm the formula name and executable do not conflict with existing packages. A proposed fully qualified install command is `brew install funelk/tap/igit`; this tap and formula are not asserted to exist. Declare any verified executable conflicts rather than overwriting another utility. Case-only spelling changes do not establish registry-name availability.

A CLI belongs in a formula rather than an application cask. Initially choose either a source formula using the immutable tagged source archive and Rust build dependency, or an architecture-selecting binary formula for the matching reviewed archives. Use the real SHA-256 of the chosen download; the source archive checksum is different from a binary archive checksum. Install `igit`, require Git, and generate/install supported completions.

A meaningful formula test should initialize a temporary Git repository and run `igit --print`, in addition to checking `--version`/completions. Follow the [formula contribution guide](https://docs.brew.sh/Adding-Software-to-Homebrew) and [Rust formula conventions](https://docs.brew.sh/Language-Specific-Formulae#rust), including build/install, `brew test`, strict audit and style checks. Submit to homebrew/core only after resolving naming and satisfying its acceptance policy; owning a tap does not reserve the core name.

## WinGet: portable archive plus reviewed manifests

After publishing the Windows ZIP:

1. Confirm `funelk.iGit` is available and the Publisher metadata accurately identifies the release owner.
2. Use [WinGetCreate or YAMLCreate](https://learn.microsoft.com/en-us/windows/package-manager/package/manifest) to generate the manifests from the immutable Windows archive URL. A ZIP-wrapped portable executable needs the archive/portable fields supported by the current schema, the exact internal executable path (`igit.exe`), and the intended command alias (`igit`). Confirm Git dependency handling.
3. Use the actual ZIP SHA-256, not an extracted executable hash. Keep PackageIdentifier/PackageVersion consistent with the manifest directory. Do not use a GitHub Actions artifact URL or `releases/latest` as an immutable installer URL.
4. Run `winget validate <manifest-directory>` and the Windows Sandbox install/uninstall test from winget-pkgs. Verify PATH registration, command alias, completion behavior and a Git repository session.
5. Submit the manifest PR under `manifests/f/funelk/iGit/VERSION/` only after validation. Follow the [submission process](https://learn.microsoft.com/en-us/windows/package-manager/package/repository); repository acceptance and source indexing are external steps.

No WinGet manifest is asserted valid merely from this runbook or from building a ZIP. Signing can improve provenance/trust but is not being represented here as a universal portable-package prerequisite.

## Other channels

- **Scoop:** an owned bucket can consume the same Windows ZIP. Set URL/hash, `bin: "igit.exe"`, Git dependency and tested `checkver`/`autoupdate` rules. Follow the official [manifest](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifests) and [update](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifest-Autoupdate) guides; test install/update/uninstall before committing metadata.
- **crates.io:** check the real `igit` package and ownership first. No availability was established by the current web checks. If unavailable, choose a distinct package name and explicitly retain `[[bin]] name = "igit"` if desired. Then run `cargo package --locked` and `cargo publish --locked --dry-run` from a clean release checkout; review packaged files before authenticated publishing. See [Cargo publish](https://doc.rust-lang.org/cargo/commands/cargo-publish.html). Publishing is separate from this draft workflow.
- **Nix:** the flake exports igit/default; validate with `nix flake check` and a real build before advertising it. The Cachix workflow is manual and requires an owned cache; upstream credentials/cache URLs are not reused.
- **Mise/AUR/other registries:** prefer consuming the same immutable release assets, then submit channel-specific metadata and checks. Upstream Gitu entries are unrelated to this fork's installation status.

Keep actual platform/package-manager validation results with release evidence. This runbook and CI definitions describe the prepared process, not completed external publication.
