# bindelta

A console-based binary file diff viewer written in Rust.

## Project Layout

- `Cargo.toml` — package manifest
- `src/main.rs` — CLI entry point
- `src/lib.rs` — library root and argument parsing

## Usage

```sh
cargo run -- <LEFT> <RIGHT>
```

Options:

- `-h`, `--help` — print help information
- `-V`, `--version` — print version

## Development

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```
