# 22. Appendix

## A — Keywords

`mut`, `own`, `if`, `else`, `let`, `match`, `while`, `for`, `in`, `loop`, `return`, `break`, `continue`, `struct`, `enum`, `trait`, `impl`, `pub`, `import`, `as`, `true`, `false`, `self`, `unsafe`, `async`, `await`, `and`, `or`, `not`.

## B — Standard Library Modules

- `std.io`: `read_line`, `read_int`, `read_float`, `input`, `input_int`, `input_float`, `write`, `eprint`
- `std.math`: `abs`, `abs_f`, `min`, `max`, `clamp`, `pow`, `sqrt`, `floor`, `ceil`, `sin`, `cos`, `log`, `pi`, `e`, `rand_int`
- `std.strings`: `trim`, `to_upper`, `to_lower`, `contains`, `starts_with`, `ends_with`, `replace`, `split`, `join`
- `std.collections`: `map_new`, `map_set`, `map_get`, `map_has`, `map_remove`, `map_len`, `map_keys`
- `std.mem`: `box_new`, `box_get`, `box_set`, `box_free`, `rc_new`, `rc_clone`, `rc_get`, `rc_count`, `rc_drop`
- `std.sync`: `spawn`, `join`, `chan_new`, `chan_send`, `chan_recv`, `mutex_new`, `mutex_lock_get`, `mutex_set_unlock`
- `std.fs`, `std.env`, `std.time`, `std.process`, `std.net` (`tcp_listen`, `tcp_accept`, `tcp_connect`, `tcp_write`, `tcp_read`, `tcp_close`)

## C — Editors & Tooling

- **Zed** (`editors/zed`): Tree-sitter grammar + `swan lsp` integration.
- **VS Code** (`editors/vscode`): TextMate grammar, `swan lsp` client, `F5` run task.
