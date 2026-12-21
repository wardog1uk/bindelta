# bindelta

A console-based binary file diff viewer written in Rust.

## Project Layout

- `Cargo.toml` — package manifest (zero external dependencies)
- `src/main.rs` — CLI entry point
- `src/lib.rs` — library root and `run_diff` orchestration
- `src/cli.rs` — command-line argument parsing
- `src/diff.rs` — binary loading, entropy/FNV-1a metrics, and hunk grouping
- `src/app.rs` — interactive cursor and scroll navigation state
- `src/ui.rs` — 24-bit TrueColor side-by-side dashboard renderer
- `src/term.rs` — cross-platform raw terminal mode, resize handling, and input decoder (Win32 Console API on Windows, `stty`/POSIX on Unix)

## Usage

```sh
cargo run -- <LEFT> <RIGHT>
```

Options:

- `-h`, `--help` — print help information
- `-V`, `--version` — print version

## Keybindings

- `↑` / `↓` or `k` / `j` — move cursor by row
- `←` / `→` or `h` / `l` — move cursor by 1 byte
- `PgUp` / `PgDn` or `Ctrl+U` / `Ctrl+D` — scroll by page
- `g` / `Home` and `G` / `End` — jump to start or end of file
- `n` / `Tab` and `p` / `Shift+Tab` — jump to next or previous diff hunk
- `q` / `Esc` / `Ctrl+C` — quit

## Development

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```
