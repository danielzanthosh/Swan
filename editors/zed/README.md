# Swan Language Support for Zed

Provides `.swan` file recognition, comment/bracket configuration, Tree-sitter highlight queries, and `swan lsp` integration.

## Installation (Dev Extension)
1. Build the `swan` binary (`cargo +stable-x86_64-pc-windows-gnu build --release`) and ensure `swan` is on your `PATH`.
2. In Zed, open the Command Palette and run **zed: install dev extension**, then select `editors/zed`.
3. Note: Zed requires a compiled `tree-sitter-swan` grammar for full Tree-sitter highlighting; LSP diagnostics, hover, go-to-definition, document symbols, and completions work immediately via `swan lsp`.
