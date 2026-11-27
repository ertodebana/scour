# AGENTS.md

Rules for AI coding agents working here. Each one comes from a real mistake
found in this codebase; the lessons apply to any project.

## 1. Destructive actions must never be able to remove the last copy
*Here:* marking a duplicate group marked every member, so one keypress plus
confirm deleted all copies of the data.
*General:* any bulk delete/overwrite needs an invariant that keeps at least one
survivor, enforced in code (not just a warning in the UI) and covered by a test.

## 2. Background work must be tied to the state it was started for
*Here:* a rescan replaced the tree while old scan/hash threads kept running;
their late results carried node ids from the old tree, which then pointed at
different files in the new one.
*General:* tag async results with a generation/epoch id and drop stale ones.
Never let an index, id or handle outlive the collection it indexes.

## 3. Reset shared state when restarting work
*Here:* rescan reused the cancel flag and progress counters, so a scan after a
cancel stopped instantly and counters accumulated across runs.
*General:* "restart" means fresh flags, counters and channels. Write the test
that does run → cancel → run again.

## 4. Model the domain correctly, not just plausibly
*Here:* hard links were reported as duplicates and counted twice; sizes used
apparent length instead of allocated blocks.
*General:* learn the real semantics (inodes, sparse files, time zones, Unicode,
money rounding...) before writing logic. Plausible output that is wrong is
worse than a crash.

## 5. One source of truth for derived values
*Here:* incremental totals included a directory's own size, the final
recompute did not, so numbers changed when the scan finished.
*General:* if two code paths compute the same thing, make one call the other
or test that they agree.

## 6. Keep slow I/O off the UI/event thread
*Here:* cleanup ran synchronously; a cross-filesystem move froze the TUI.
*General:* anything that can take unbounded time goes to a worker with
progress and cancellation.

## 7. Follow platform conventions instead of inventing them
*Here:* a private trash dir instead of the freedesktop Trash, so users could
not find or restore files with normal tools.
*General:* use the standard location/format/spec when one exists.

## 8. Expensive work should be opt-in
*Here:* duplicate hashing started automatically after every scan, reading
potentially the whole disk.
*General:* do not trigger heavy I/O, network or cost without user intent.

## 9. No dead code, no needless copies
*Here:* unused `root_dev` block, an extra `stat` per directory, a full HashMap
cloned per worker, child lists cloned per node.
*General:* delete what is unused; share with `Arc`/borrows instead of cloning.

## 10. Passing tests are not proof of correctness
*Here:* all 57 tests passed while every bug above existed.
*General:* test the dangerous paths (delete, restart, concurrency, edge
semantics), not only the happy path.

## Workflow
- `cargo build && cargo test` must pass before every commit.
- Small focused commits, one fix each, with a test for the bug.
