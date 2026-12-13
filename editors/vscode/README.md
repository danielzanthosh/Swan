# Swan Language Support for VS Code

Provides syntax highlighting, bracket/comment configuration, and full LSP integration (`swan lsp`) with zero npm dependencies.

## Features
- `.swan` file recognition & TextMate syntax highlighting (including `\(...)` string interpolation)
- Live compiler diagnostics (parse, resolution, type checking, match exhaustiveness)
- Hover type information
- Go-to-definition
- Document outline symbols
- Keyword, type, and symbol completions
- Run active `.swan` file via `F5` / `Ctrl+F5` or the editor Run button (`swan run`)

## Installation
1. Build the `swan` binary (`cargo +stable-x86_64-pc-windows-gnu build --release`) and ensure `swan` is on your `PATH` (or set `swan.executablePath` in VS Code settings).
2. Copy or symlink `editors/vscode` to `~/.vscode/extensions/swan-language`, or open `editors/vscode` in VS Code and press `F5` to launch an Extension Development Host.
