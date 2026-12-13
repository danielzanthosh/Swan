# The Swan Programming Language

**Write at the level you think. Control at the level you need.**

Welcome to *The Swan Programming Language*, the comprehensive guide to Swan 0.1.0. Swan is a statically typed, multi-paradigm, ownership-safe programming language designed to combine clean, readable syntax with deterministic memory management and native compilation.

## Who Swan Is For

- **Learners & Application Developers** who want approachable syntax, instant `swan run` feedback, and progressive complexity.
- **Systems Programmers** who want deterministic ownership, NLL-style borrow checking, `Drop` destructors, and standalone native executables without a mandatory garbage collector.
- **Tooling & Backend Engineers** who want first-class CLI tooling (`swan` & `swanc`), LSP integration, and a cohesive standard library.

## Two Execution Backends, One Semantics

- `swan run` — tree-walking interpreter for rapid iteration.
- `swan build` / `swanc` — native C11 compilation via your system C compiler (`-g` in debug, `-O2` in `--release`).
- `swanc --emit llvm-ir` — target-independent textual LLVM IR emission.
