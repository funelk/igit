# Installing iGit

The executable and Cargo package are named `igit`; the display name is iGit. Git must be available on PATH. The intended publishing repository is `funelk/igit`; these instructions do not assert that a release or package-manager listing already exists.

## From a checkout

```sh
cargo install --path . --locked
igit --version
igit --help
```

Once the publishing repository contains this source, installation from Git is:

```sh
cargo install --git https://github.com/funelk/igit.git --locked
```

Use `cargo install igit --locked` only after confirming that the crates.io package is owned by this project and a release has been published. Name availability has not been established. Case changes such as `iGit` are not a reliable solution to registry/package-manager name conflicts.

## Release archives

After a maintainer publishes a reviewed release, download the archive for your target from [funelk/igit releases](https://github.com/funelk/igit/releases), verify its entry in SHA256SUMS, and put `igit` or `igit.exe` on PATH. Archives contain the executable at their root, plus README and license. Native builds also include shell completions.

The release workflow prepares macOS arm64/x86_64, Windows x86_64 MSVC, and Linux x86_64 GNU/musl artifacts. CI configuration is not evidence that each target has been successfully released or tested. Linux GNU builds inherit the runner's libc compatibility requirements; musl builds require their own runtime smoke test.

## Package managers

The proposed initial Homebrew channel is an owned tap, such as `funelk/tap/igit`; that tap/formula has not been created by this change. Confirm formula-name and executable availability before publication. Do not assume the unqualified `brew install igit` refers to this project.

WinGet's proposed package identifier is `funelk.iGit`, pending availability and publisher review. A future installer command would be `winget install --id funelk.iGit --exact`; it becomes valid only after the manifest is accepted. A dedicated Scoop bucket is another option for Windows portable archives.

Upstream `pacman -S gitu`, `mise use gitu`, and the upstream Cachix cache do not install this fork. See [releasing](releasing.md) for publishing and validation steps.

## Shell completions

Generate scripts without entering a repository:

```sh
igit completion bash > ~/.local/share/bash-completion/completions/igit
igit completion zsh > ~/.zfunc/_igit
igit completion fish > ~/.config/fish/completions/igit.fish
```

Create destination directories first. The Zsh directory must be on `$fpath`. PowerShell and Elvish scripts are available through `igit completion powershell` and `igit completion elvish` respectively.

## Nix

The local flake exports `packages.<system>.igit` and `packages.<system>.default`. Build with `nix build .#igit`. For another flake, use `igit.url = "github:funelk/igit"` once the repository is available, then select `inputs.igit.packages.${pkgs.system}.default`.

No fork-owned binary cache is assumed. The Cachix workflow is manual and requires an explicitly owned cache name and credential.
