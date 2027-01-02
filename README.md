# Kiri

A fast, lightweight Minecraft launcher for the terminal.

> Early release: tested on Linux, with prebuilt releases for Linux and Windows (`x86_64`). Windows support is experimental, and macOS requires building from source.

## Why Kiri

- **Fast and self-repairing** — starts instantly and uses minimal disk and memory. Game files, libraries, assets, Java runtimes (`kiri java`), and downloaded mods/packs are shared across instances and automatically verified, with full `--offline` support and running-instance safeguards.
- **Built-in mod loaders & migration** — Fabric, Forge, Quilt, and NeoForge install automatically with no separate installer windows. Migrate instances across versions or loaders with `kiri instance migrate` without losing worlds, or import existing setups from Prism Launcher and the official launcher.
- **Declarative manifests** — describe one or many instances (settings, loaders, mods, plugins, packs, datapacks, options, multiplayer servers, and config overrides) in a `kiri.toml` file, preview or apply changes with `kiri sync`, validate with `kiri manifest check`, and export existing setups with `kiri manifest export`.
- **Content, worlds, and files** — search, install, update, and toggle Modrinth mods, resource packs, shader packs, world datapacks, and `.mrpack` modpacks (`kiri clean` prunes unused files). Manage worlds, multiplayer server lists, `options.txt`, mod configs, logs, crash reports, screenshots, and world or config backups.
- **Local dedicated servers** — create Vanilla, Fabric, Quilt, Paper, Forge, and NeoForge servers with `kiri instance add-server`, preconfigured for localhost (`127.0.0.1`, `online-mode=false`), with `kiri plugin` management for Paper, `server.properties` editing via `kiri options`, and `--json` readiness events.
- **Headless mode & automation** — run Minecraft 26.3+ without a window, sound, or rendering (`--headless [full-rate|offscreen]`), control the game over an interactive or piped console (Unix), launch multiple isolated `--client` sessions sharing mods/packs, run detached in the `--background` with `ps`, `logs`, and `stop`, set `--time-limit`, and emit `--json` process metadata.
- **Interactive shell & direct commands** — run `kiri` on its own for live suggestions, tab completion, history, command aliases, and 26+ built-in themes (plus custom themes), or run commands directly from your terminal or scripts.

## Install

Download a prebuilt archive (Linux or Windows `x86_64`, with `.sha256` checksums) from the [GitHub Releases](https://github.com/vesper-mc/kiri/releases) page and place the `kiri` binary on your `PATH`.

Or build and install from source with [Cargo](https://rustup.rs/) (requires Rust 1.101+):

```sh
git clone https://github.com/vesper-mc/kiri.git
cd kiri
cargo install --path crates/cli
```

This installs `kiri` into `~/.cargo/bin` (or `%USERPROFILE%\.cargo\bin` on Windows). Make sure that folder is in your `PATH`, then check with `kiri --version`.

## Quick start

Start the interactive shell:

```sh
kiri
```

Or run commands directly:

```sh
# Launch a version right away (creates an instance automatically)
kiri run 1.21.4

# Create a modded instance (fabric, forge, quilt, or neoforge)
kiri instance add survival 1.21.4 fabric
kiri mod install survival sodium
kiri launch survival

# Play without hitting the network, or preview the exact launch command
kiri launch survival --offline
kiri launch survival --dry-run

# Import from Prism Launcher or the official launcher, or migrate an instance
kiri instance import-from prism
kiri instance migrate survival 1.21.5 --backup

# Manage worlds, backups, modpacks, and logs
kiri backup world create survival "My World"
kiri modpack import ./pack.mrpack
kiri log view survival

# Run a local dedicated server (vanilla, fabric, quilt, paper, forge, or neoforge)
kiri instance add-server local 1.21.4 paper
kiri plugin install local luckperms
kiri launch local --background
kiri ps
kiri logs local --follow
kiri stop local

# Run headless (Minecraft 26.3+), with isolated offline clients or a time limit
kiri launch test --headless --client bot1 --time-limit 5m

# Manage Java runtimes
kiri java list
kiri java check survival

# Declarative manifests (kiri.toml)
kiri manifest export survival
kiri manifest check
kiri sync --dry-run
kiri sync

# Sign in with Microsoft (or stay offline)
kiri account add
kiri login offline
```

Run `kiri help` or `kiri help <command>` for usage details. In headless mode on Unix, type `help` at the console prompt (or pipe commands over stdin) to control the client.

## Roadmap

- [x] Headless mode with control console (Minecraft 26.3+)
- [x] Local server instances (Vanilla, Fabric, Quilt)
- [x] Log and crash report commands (`kiri log`, `kiri crash`)
- [x] Additional server platforms (Paper, Forge, NeoForge)
- [x] `--json` output across all commands
- [x] Background instances with `ps`, `stop`, and `logs`
- [x] Java runtime management (`kiri java list`)
- [x] Declarative instance manifest (`kiri.toml` + `kiri sync`)
- [ ] Graphical interface

## License

[MIT](LICENSE)
