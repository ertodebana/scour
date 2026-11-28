<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
  <img src="assets/logo.svg" alt="SCOUR — find what's buried" width="440">
</picture>

<p>
  <a href="https://github.com/ertodebana/scour/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ertodebana/scour/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-E5B84B"></a>
  <img alt="Rust" src="https://img.shields.io/badge/rust-stable-9DB86A?logo=rust&logoColor=white">
  <img alt="Platform: Linux" src="https://img.shields.io/badge/platform-linux-1F2328?logo=linux&logoColor=white">
  <img alt="Built with Ratatui" src="https://img.shields.io/badge/built%20with-ratatui-2E3440">
</p>

<p>
  <a href="#installation">Install</a> ·
  <a href="#usage">Usage</a> ·
  <a href="#keyboard-shortcuts">Keys</a> ·
  <a href="#the-cleanup-workflow">Cleanup</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<img src="assets/demo.gif" alt="SCOUR scanning a directory, then showing largest files, duplicates, treemap and search" width="900">

</div>

## Why SCOUR

| | |
| --- | --- |
| ⚡ **Fast** | Threaded scanner with live progress; cancel any time with `esc`. |
| 🔍 **Investigative** | Largest, oldest, recent, empty, file types, duplicates and a treemap. |
| 🛡️ **Safe** | Nothing is deleted without a confirmed dialog; trash is the default; the last copy of a duplicate is never removed. |
| 🖥️ **Anywhere** | One static binary. Works the same over SSH as on a desktop. |

SCOUR is a terminal disk explorer and filesystem analysis tool for Linux. It scans a
directory tree, shows where the space actually went, and lets you hunt down
duplicates, forgotten files and oversized directories without leaving the
terminal.

It is built for two places: a personal workstation where you want a fast visual
answer to *"where did my disk space go?"*, and a headless server reached over SSH
where you only have a terminal and no room for a GUI.

SCOUR is an **investigative tool, not a cleaner**. It never deletes anything on
its own. Cleanup is always an explicit, confirmed action, and the reversible
path — moving entries into a trash directory — is always offered next to the
irreversible one.

```
 SCOUR find what's buried                                            /var/log
 412.3 MiB total · 12,481 files · 318 directories                  EXPLORER size
────────────────────────────────────────────────────────────────────────────────
╭ journal ───────────────────────────────────────────────────────╮╭ Detail ──────────╮
│  systemd                       318.2 MiB                  ███████████████·       ││systemd                          │
│  nginx                          24.1 MiB                  █···············       ││/var/log/journal/systemd         │
│  README                         1.2 KiB                  ················       ││                                 │
│                                                                        ││Type        directory             │
│                                                                        ││Size        318.2 MiB            │
│                                                                        ││Of parent   77.2%                │
│                                                                        ││Files       9,884                │
│                                                                        ││Dirs        112                   │
│                                                                        ││Modified   2026-11-27 22:44:08   │
│                                                                        ││Mode        755                  │
│                                                                        ││Owner       uid 1000 · gid 1000 │
│                                                                        ││                                 │
│                                                                        ││LARGEST CHILDREN                │
│                                                                        ││  remote        █████████ 280M   │
│                                                                        ││  system.journal ████ 38M       │
╰────────────────────────────────────────────────────────────────╯╰─────────────────╯
```

## Features

- **Fast threaded scanner** — walks the tree on a pool of worker threads, reports
  live progress, and can be cancelled with `esc`. Permission errors, vanished
  files, symlinks and mount points are handled without aborting the scan.
- **Interactive explorer** — drill into directories, sort by size, name, file
  count or modification date, and watch proportional size bars update.
- **Discovery views** — largest files, largest directories, oldest files,
  recently modified files, empty directories, a file type breakdown and
  duplicate detection.
- **Accurate duplicate detection** — files are bucketed by exact size first and
  only the survivors are hashed, so identical files are found by content, never
  by name.
- **Treemap visualisation** — a squarified treemap of the current directory with
  selection, drill-down and a proportional list fallback for small terminals.
- **Safe cleanup** — mark entries, review the exact paths and the total size,
  then either move them to a trash directory (reversible) or delete them
  permanently behind an explicit second confirmation.
- **Search and filters** — search the whole tree by name or path, filter by
  size, age or extension. Filters apply to the results already in memory, so
  nothing is ever rescanned behind your back.
- **No daemon, no server, no cloud.** A single static binary that works the same
  over SSH as it does on a desktop.

## Installation

### From source

```bash
git clone https://github.com/ertodebana/scour.git
cd scour
cargo build --release
sudo install -m 0755 target/release/scour /usr/local/bin/scour
```

The release profile is tuned (`lto`, `strip`, `opt-level = 3`), so the binary is
small and quick to start. A recent stable Rust toolchain is required.

### Verify the build

```bash
cargo test          # unit, scanner and rendering tests
cargo build --release
```

## Usage

```
scour                      scan the current directory
scour /var                scan a system directory
scour ~/Downloads         scan a user directory
scour / --max-depth 3     scan only the top three levels
scour --help              full option list
```

### Options

| Option | Description |
| --- | --- |
| `-j, --jobs <N>` | number of worker threads used while scanning |
| `--max-depth <N>` | limit how deep the scan descends |
| `--min-size <SIZE>` | only report files at least this large (`50M`, `1G`, `512K`) |
| `--follow-symlinks` | follow symlinks instead of recording them as leaf entries |
| `--cross-device` | descend into directories on other filesystems |
| `--no-hidden` | skip hidden files and directories |
| `--apparent-size` | report apparent file sizes instead of disk usage (the default) |
| `--duplicates` | hash for duplicates right after the scan (otherwise only when the duplicates view is opened) |
| `--quick-hash` | hash only the head and tail of large files (faster, may produce false positives) |
| `--trash-dir <DIR>` | where the reversible cleanup action puts entries |
| `--largest` | open with the largest-files view |
| `-h, --help` / `-V, --version` | help and version |

### Configuration file

SCOUR reads `~/.config/scour/config.toml` when it exists:

```toml
# Directory used for the reversible cleanup action.
trash_dir = "/home/you/.local/share/Trash"

# Worker threads used while scanning.
jobs = 4

# Hash for duplicates right after every scan (same as --duplicates).
duplicates = false
```

Command line options always win over the configuration file.

## Keyboard shortcuts

### Navigation

| Key | Action |
| --- | --- |
| `↑` `↓` / `j` `k` | move the selection |
| `PageUp` / `PageDown` | jump twenty rows |
| `Home` / `End` | first / last row |
| `enter` | open a directory (or expand a duplicate group) |
| `backspace` / `h` | go to the parent directory |
| `tab` / `shift+tab` | next / previous view |

### Views

| Key | View |
| --- | --- |
| `1` | explorer |
| `2` | largest files |
| `3` | largest directories |
| `4` | oldest files |
| `5` | recently modified files |
| `6` | empty directories |
| `7` | file types |
| `8` / `d` | duplicates |
| `9` / `t` | treemap |

### Analysis

| Key | Action |
| --- | --- |
| `/` | search the whole tree by name or path |
| `f` | filter by size, age, extension or name |
| `s` | sort options (`d` flips the direction) |

### Cleanup

| Key | Action |
| --- | --- |
| `space` | mark the selected entry (on a duplicate group: every copy but the oldest) |
| `x` | open the cleanup dialog for the marked entries |
| `c` | clear all marks |
| `r` | rescan the root |
| `?` | full help overlay |
| `esc` | cancel the current dialog, clear the search, or cancel a running scan |
| `q` / `ctrl+c` | quit |

A contextual help bar at the bottom of the screen always shows the keys that
apply to what you are doing right now.

## The cleanup workflow

1. Mark entries with `space`. Marked rows are flagged with `◉`.
2. Press `x`. The dialog lists the **full path** and the size of every marked
   entry, together with the total.
3. Choose the action:
   - **Move to trash** — entries are moved into the trash directory and a
     `.trashinfo` sidecar records where they came from. Reversible.
   - **Delete permanently** — irreversible. A second dialog spells this out and
     only acts when you press `D`.
   - **Cancel** — nothing happens.

SCOUR never escalates permissions and never uses `sudo`. If a file cannot be
removed, the failure is reported and the remaining entries are still processed.

The default trash location is the freedesktop.org home trash
(`$XDG_DATA_HOME/Trash`, usually `~/.local/share/Trash`), so file managers and
`gio trash --restore` can restore entries. Entries on another filesystem are
copied there and then removed. The location can be
changed with `--trash-dir` or in the configuration file.

## Duplicate detection

Duplicate detection is opt-in: it runs when the duplicates view is first
opened, or right after the scan with `--duplicates`. It is a two stage process:

1. Every file is bucketed by its exact (apparent) length. Extra hard links of
   an inode are the same file, not duplicates, and are skipped. Groups with a single member are
   discarded without touching the disk.
2. The remaining candidates are read and hashed with BLAKE3 in parallel. Two
   files are reported as duplicates only when both their size *and* their
   content hash match.

Filenames are never used to decide that two files are the same. With
`--quick-hash` only the first and last megabyte of a file plus its exact length
are hashed; that is much faster on very large files but carries a small risk of
false positives, so it is opt-in.

Cleanup never removes every copy of a duplicate group: marking a group leaves
the oldest copy unmarked, and a cleanup that would remove all members is
refused.

## Safety properties

- Symlinks are **never** followed by default. A symlink is recorded as a leaf
  entry with the size of the link itself, so a link to a huge archive does not
  inflate the numbers.
- Mount points are **not** descended into by default, which keeps the scan inside
  the selected root.
- The scan never leaves the selected root unless `--cross-device` is given.
- Unreadable directories are recorded as issues and skipped; they never abort
  the scan.
- Nothing is ever deleted automatically.

## Performance notes

- The tree is stored in a flat arena and paths are rebuilt on demand, so memory
  scales with the number of entries rather than with the total length of every
  path.
- The scanner uses a small pool of worker threads (`--jobs`, default: number of
  CPUs minus one, capped at eight) so a busy machine is not hammered.
- The interface stays responsive during a scan: the scan runs on its own thread
  and the renderer only reads a snapshot under a short lock.
- Sorted indexes (largest files, oldest files, empty directories, …) are built
  once per scan and reused by every view and every filter.

## Project layout

```
src/
  main.rs         terminal setup and the event loop
  app.rs          application state, key handling, dialogs
  cli.rs          argument parsing and the configuration file
  cleanup.rs      trash and permanent deletion primitives
  views.rs        the rows shown by the screens
  fs/
    model.rs      the scanned tree
    scanner.rs    the threaded, cancellable scanner
    dupe.rs       duplicate detection
    ftype.rs      file type classification
  ui/
    mod.rs        all rendering
    theme.rs      colours and styles
    widgets.rs    reusable pieces
    treemap.rs    squarified treemap layout
```

## Contributing

Bug reports, ideas and pull requests are welcome. Read
[CONTRIBUTING.md](CONTRIBUTING.md) first; security problems go through
[SECURITY.md](SECURITY.md), not public issues. Everyone taking part follows the
[Code of Conduct](CODE_OF_CONDUCT.md).

## License

[MIT](LICENSE).
