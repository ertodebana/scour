# Contributing to SCOUR

Thanks for helping. SCOUR deletes files on request, so correctness matters more
than speed of review. Please read this page before opening a pull request.

## Getting started

```bash
git clone https://github.com/ertodebana/scour.git
cd scour
cargo build
cargo test
cargo run -- ~/Downloads          # try it on a real directory
cargo run --example screens       # render every screen to stdout
```

A recent stable Rust toolchain is required.

## Reporting bugs and ideas

- **Bugs:** use the *Bug report* issue form. Include `scour --version`, your
  distro, the filesystem type and the exact command line.
- **Features:** use the *Feature request* form and describe the problem first,
  the solution second.
- **Security issues** (anything that could delete or expose the wrong file):
  do **not** open a public issue, see [SECURITY.md](SECURITY.md).

## Pull requests

1. One focused change per pull request, one fix per commit.
2. Every bug fix comes with a test that fails without the fix.
3. `cargo build && cargo test` must pass before every commit.
4. Run `cargo fmt` on the files you touched.
5. Update `README.md` when you change a flag, a key binding or a default.

### Rules that come from real bugs

[AGENTS.md](AGENTS.md) lists ten rules, each learned from a bug that shipped
here. They apply to human contributors too. The short version:

- A bulk delete must never be able to remove the last copy; enforce it in code
  and test it.
- Background results must carry the generation they were started for; drop
  stale ones.
- Restarting work means fresh flags, counters and channels.
- Model the domain correctly: inodes, hard links, sparse files, mount points.
- Keep slow I/O off the UI thread.
- Follow platform conventions (for example the freedesktop.org Trash spec).
- Expensive work, such as hashing the whole disk, stays opt-in.
- Test the dangerous paths, not only the happy path.

## Code layout

See [Project layout](README.md#project-layout) in the README.

## Code of conduct

By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
