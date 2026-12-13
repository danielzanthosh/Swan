# 14. More About swan and Packages

- **Profiles**: `swan build` emits debug binaries with `-g`; `swan build --release` enables `-O2`.
- **Dependencies**: `swan add <pkg> --path <dir>` and `swan remove <pkg>` update `swan.toml` and `swan.lock`.
- **Direct Compiler (`swanc`)**: Supports `--emit bin|llvm-ir|check|ast|mir|run` and `--error-format human|json`.
