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

## `boa_ast`: `this` in nested arrow functions

`boa_ast` is boa 0.22.0 with one fix in `src/scope.rs` and `src/scope_analyzer.rs`.
Upstream, `this` used in an arrow only kept alive the `this` of the nearest
enclosing function scope, and an arrow counts as one. So in

    function f() { return (() => (() => this)())(); }

the inner arrow's `this` was the global object, not `f`'s. Modern bundled code
(React, GitHub's and YouTube's scripts) is full of arrows inside arrows. The
scope analyser now counts how many arrows enclose `this` and marks the function
outside all of them. Keep this patch until boa fixes it upstream.

Drop this folder and the `[patch.crates-io]` lines when Servo and boa agree on
an ICU version and boa has the arrow `this` fix.

## Scope binding lookup index (`src/scope.rs`)

Scope analysis looked bindings up by scanning a `Vec` and comparing names, which is
quadratic in the number of bindings. Closure-compiled bundles (YouTube's app is one
9.8 MB function scope with tens of thousands of bindings) spent over a minute there.
`Inner` now keeps a `name → index` `FxHashMap` beside the vector, filled on each
binding creation; `find_binding`/`position` use it instead of scanning.
