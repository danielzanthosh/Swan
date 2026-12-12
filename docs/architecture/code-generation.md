# Native Code Generation (LLVM)

> **Status:** `[Proposed]` / `[Speculative]` (Planned for Phase 6)

---

## 1. Strategy

Once Swan's type system, MIR, and ownership rules are stable:
1. Lower **MIR** to **LLVM IR** (via `inkwell` or safe bindings to LLVM C API).
2. Leverage LLVM for target-independent optimization (`mem2reg`, inlining, GVN, loop vectorization) and machine code generation (x86_64, ARM64, WebAssembly).
3. Emit platform object files (`.o` / `.obj`) and invoke the system linker (or `lld`) to produce native executables.

## 2. Semantic Equivalence Requirement

- The LLVM backend MUST implement the exact same semantics as the interpreter:
  - Same `Int` (`i64`) and `Float` (`f64`) widths.
  - Same overflow and division-by-zero trapping behavior.
  - Same deterministic `Drop` ordering (reverse declaration order at scope exit).
- **Testing**: Run the entire semantic test suite against *both* the interpreter and the LLVM backend to guarantee zero divergence.
