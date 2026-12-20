# Kiri

A fast, lightweight Minecraft launcher for the terminal.

> Early release: tested on Linux; macOS and Windows support is experimental.

## Why Kiri

- **Fast and lightweight** — starts instantly and uses minimal disk and memory.
- **Shared, self-repairing files** — game files, libraries, assets, and Java runtimes are shared across instances and automatically verified, with full `--offline` support.
- **Built-in mod loaders** — Fabric, Forge, Quilt, and NeoForge install automatically with no separate installer windows. Switch loaders or change versions in place without losing your worlds.
- **Mods, modpacks, and backups** — search and install Modrinth mods with their dependencies, enable or disable mods, import/export `.mrpack` modpacks, and back up worlds or configs.
- **Interactive shell & direct commands** — run `kiri` on its own for live suggestions, tab completion, history, and 26+ built-in themes (plus custom themes), or run commands directly from your terminal or scripts.

## Install

Build and install with [Cargo](https://rustup.rs/) (requires Rust 1.100+):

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

# Play without hitting the network
kiri launch survival --offline

# Preview the exact launch command
kiri launch survival --dry-run

# Back up a world or import a modpack
kiri backup world create survival "My World"
kiri modpack import ./pack.mrpack

# Sign in with Microsoft (or stay offline)
kiri account add
kiri login offline
```

Run `kiri help` or `kiri help <command>` for usage details.

## Roadmap

- [ ] Graphical interface
- [ ] Background instances with `ps`, `stop`, and `logs`
- [ ] Local server instances (Vanilla, Fabric, Paper, NeoForge)
- [ ] Java runtime management (`kiri java list`)
- [ ] Declarative instance manifest (`kiri.toml` + `kiri sync`)
- [ ] Crash and log inspector
- [ ] `--json` output for scripting
- [ ] Headless mode for servers and bots

## License

[MIT](LICENSE)
