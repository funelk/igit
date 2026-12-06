# iGit

A responsive terminal Git client, forked from [Gitu](https://github.com/altsem/gitu) and inspired by Magit. The product name is **iGit**; the Cargo package, Rust crate and executable are **igit**.

iGit keeps an inline, foldable review layout and adds asynchronous repository reads, merged Changes, Tree/List views, syntax-highlighted Unified/Side-by-side diffs, block review, Refs and commit graphs. Queries and previews are bounded for interactivity; see the [architecture overview](docs/overview.md) for ownership, data flow and current limits.

```sh
cargo install --path . --locked
igit
```

Git must be installed and available on PATH. The provisional publishing repository is [funelk/igit](https://github.com/funelk/igit). Registry and package-manager name availability and ownership must be checked separately; upstream Gitu packages are not this fork.

- [Installation and shell completion](docs/installing.md)
- [Architecture and UI overview](docs/overview.md)
- [Release and packaging workflow](docs/releasing.md)
- [Development tooling](docs/dev-tooling.md)

## Interaction

Use `v s` for Status, `v r` for Refs and `v g` for Graph. On supported file groups, `v t` selects Tree and `v l` selects List. `Tab` changes groups, left/right collapse or expand, and Space stages/unstages the selected supported target. `/` starts search; `n` and `N` repeat in opposite directions; Esc cancels search. Prefix panels and Help show effective bindings and available operations.

## Configuration

Override the shipped [defaults](src/config/default_config.toml) in:

- Linux/macOS: `~/.config/igit/config.toml` (subject to the platform/XDG configuration strategy).
- Windows: `%APPDATA%\igit\config.toml`.

Configuration is read from `igit/config.toml` under the platform configuration directory. `--config` selects an explicit file. This unreleased project does not migrate earlier project names or keybinding schemas.

File editing checks `IGIT_SHOW_EDITOR`, `VISUAL`, `EDITOR`, then `GIT_EDITOR`. Git controls its own commit-message editor. `igit --log` writes `igit.log`.

## Attribution

This project derives from [altsem/gitu](https://github.com/altsem/gitu). Original upstream history and changelog entries remain historical records. The [MIT license](LICENSE) is retained. Existing upstream distribution packages, cache credentials and release ownership are not inherited by this fork.
