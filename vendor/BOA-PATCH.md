# Patched boa crates

`boa_engine` and `boa_parser` here are boa 0.22.0 from crates.io, unchanged
except for one line in each `Cargo.toml`:

- `boa_engine`: `icu_normalizer = "~2.3.0"` became `">=2.1.1, <2.4"`
- `boa_parser`: `icu_properties = "~2.3.0"` became `">=2.1.1, <2.4"`

Servo 0.9's SpiderMonkey pins ICU `~2.1`, and Cargo can't build two 2.x
versions of one crate, so without this Drift can't have both engines.

Why 0.22 at all: boa 0.20 panics ("must be declarative environment") on
`new Function("const a = 1\nreturn function(x, y) {}")()(1, 2)`, which is the
shape of every template Vue compiles at run time. 0.22 also fixes the garbage
collector bug Drift worked around before by patching boa_gc 0.20.

Drop this folder and the `[patch.crates-io]` lines when Servo and boa agree on
an ICU version.
