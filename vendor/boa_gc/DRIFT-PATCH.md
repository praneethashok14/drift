# boa_gc 0.20.0, patched for Drift

This is boa_gc 0.20.0 from crates.io (license: Unlicense OR MIT), used through
`[patch.crates-io]` in Drift's Cargo.toml. One change, in `src/lib.rs`:

The weak mark phase (ephemerons and weak maps) traced every node it took off the
queue without checking whether it was already marked. A cycle reachable from a
WeakMap entry was then walked forever, and the queue grew until the process ran
out of memory: Piano Marvel's login page (Vue + jQuery) took Drift's engine past
3 GB in seconds. `Collector::trace_queue` marks each node once and skips nodes
already marked, as boa_gc 0.22 does.

Drop this copy when Drift moves to a boa release with the fix.
