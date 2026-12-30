# Changelog

## 0.4.0 — 2026-12-30

Builds against `lattice:plugin-host@0.12.x` (lattice-wit 0.12.0).

### Build
- **Built against plugin API 0.12.0**, from crates.io; needs lattice 0.10.16
  or later. An older editor refuses the plugin and says the version it needs.

## 0.3.0 — 2026-12-16

Builds against `lattice:plugin-host@0.11.x` (lattice-wit 0.11.0).

### Build
- **Built against plugin API 0.11.0**, from crates.io; needs lattice 0.10.14
  or later. An older editor refuses the plugin and says the version it needs.

## 0.2.0 — 2026-12-14

Builds against `lattice:plugin-host@0.10.x` (lattice-wit 0.10.0).

### Added
- **`:plugins` shows which org-clients release is installed.** The manifest
  now carries `version`, filled from `Cargo.toml`, and lattice's `:plugins`
  shows it in its VERSION column. An editor that does not read the key
  ignores it.

### Build
- **Built against plugin API 0.10.0**, from crates.io; needs lattice 0.10.13
  or later. An older editor refuses the plugin and says the version it needs.

## 0.1.3 — 2026-12-10

Builds against `lattice:plugin-host@0.9.x` (lattice-wit 0.9.0).

### Build
- **Built against plugin API 0.9.0**, from crates.io; needs lattice 0.10.12
  or later. An older editor refuses the plugin and says the version it needs.

## 0.1.2 — 2026-12-04

Builds against `lattice:plugin-host@0.8.x` (lattice-wit 0.8.0).

### Build
- **Built against plugin API 0.8.0**, from crates.io; needs lattice 0.10.10
  or later. An older editor refuses the plugin and says the version it needs.

## 0.1.1 — 2026-11-27

Builds against `lattice:plugin-host@0.7.x` (lattice-wit 0.7.1).

### Build
- **CI and releases**, as org has them: the component builds from a bare
  clone on Linux and macOS, the integration suite runs against lattice and
  org `main` and fails on a skipped test, and a `vX.Y.Z` tag publishes a
  ready-built release, gated on CI and announced on Discord
  (`scripts/release.sh` cuts it).
- **Built against plugin API 0.7.1**, from crates.io; needs lattice 0.10.6
  or later.

### Added
- **`<leader>e`, the clients menu.** Find, dashboard, capture, onboard and
  archive under one key, its title naming this buffer's client. `:help
  org-clients` is the guide.
- **`:org-clients-onboard`, `:org-clients-find`, `:org-clients-archive`.**
  Add a client from a name (its file written from a skeleton and opened),
  open one from a picker, and move one into `archive/` after asking. Nothing
  is ever overwritten, and archiving refuses a file with unsaved changes.
- **The plugin.** One `.org` file per client in `org-clients.directory`
  (default `~/org/clients`, which must be inside `org.directory`). Adds the folder to org's agenda,
  a `Client` capture group with five templates that file into the client you
  pick, and a `Client` dashboard to org's agenda dispatcher. All of it is
  added to org's options, never written into yours, and follows the options
  when you change them.
