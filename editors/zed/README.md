# Swan Language Support for Zed

Provides `.swan` file recognition, comment/bracket configuration, Tree-sitter highlight queries, and `swan lsp` integration.

## Installation (Dev Extension)
1. Build and install the `swan` binary (`cargo install --path .`) and ensure `swan` is on your `PATH`.
2. In Zed, open the Command Palette and run **zed: install dev extension**, then select `editors/zed`.
3. Includes compiled Tree-sitter grammar (`grammars/swan.wasm`), highlight/bracket queries, and `swan lsp` integration (diagnostics, hover, go-to-definition, document symbols, and completions).
