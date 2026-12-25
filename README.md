# bindelta

**A fast, interactive side-by-side binary diff viewer for the terminal.**

[![Latest Release](https://img.shields.io/github/v/release/wardog1uk/bindelta?style=flat-square)](https://github.com/wardog1uk/bindelta/releases/latest)
[![License: GPL-3.0](https://img.shields.io/github/license/wardog1uk/bindelta?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-blue?style=flat-square)](https://github.com/wardog1uk/bindelta/releases/latest)

`bindelta` compares two binary files side by side with synchronized hex and ASCII panes, grouped difference hunks, file-level integrity metrics, and a live byte inspector—packaged as a single standalone binary with zero runtime dependencies.

---

## Features

- **Side-by-Side Hex & ASCII Diff** — Synchronized dual panes with color-coded modifications, additions, and deletions, one-key file swapping (`s`), plus a central diff gutter (`≠` for changed rows, `▶` for the active row).
- **Automatic Hunk Classification** — Contiguous changes are grouped and tagged as `MOD` (modified bytes), `STR` (printable ASCII strings), `ADD` (appended bytes), or `DEL` (removed bytes), with one-key jumping between hunks.
- **Live String Search** — Press `/` or `Ctrl+F` to incrementally search for strings across both files or a single file (`LEFT` / `RIGHT`), with highlighted matches and wrap-around jumping.
- **Live Cursor Inspector** — Displays the exact byte offset (hex and decimal), left/right byte values (hex, binary on wide screens, and ASCII), XOR mask, differing bit count, and little-endian `u16` / `u32` views.
- **File Summary & Metrics** — At-a-glance similarity bar, changed byte count, size delta, Shannon entropy (`H`), and FNV-1a 32-bit hash for each file.
- **Responsive & Pipe-Friendly** — Resizes cleanly with your terminal window and automatically prints a static snapshot when stdout is redirected or piped.
- **Zero Dependencies** — Distributed as a single self-contained executable for Linux, macOS, and Windows.

---

## Installation

Prebuilt binaries and one-line installers are available on the [GitHub Releases](https://github.com/wardog1uk/bindelta/releases/latest) page.

### Quick Install (Recommended)

**macOS & Linux**

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wardog1uk/bindelta/releases/latest/download/bindelta-installer.sh | sh
```

**Windows (PowerShell)**

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/wardog1uk/bindelta/releases/latest/download/bindelta-installer.ps1 | iex"
```

> **Note:** After running the installer, open a new terminal window if `bindelta` is not immediately recognized on your `PATH`.

### Manual Download from Releases

If you prefer to download the binary archive yourself:

1. Go to the [latest release](https://github.com/wardog1uk/bindelta/releases/latest) and download the archive for your platform:

   | Platform                      | Archive                                     |
   | :---------------------------- | :------------------------------------------ |
   | **Linux (x86_64)**            | `bindelta-x86_64-unknown-linux-gnu.tar.xz`  |
   | **Linux (ARM64)**             | `bindelta-aarch64-unknown-linux-gnu.tar.xz` |
   | **macOS (Intel / Rosetta 2)** | `bindelta-x86_64-apple-darwin.tar.xz`       |
   | **Windows (x64)**             | `bindelta-x86_64-pc-windows-msvc.zip`       |

2. Extract the archive and move `bindelta` (or `bindelta.exe`) into a directory on your `PATH`:
   - **macOS & Linux:**
     ```sh
     tar -xf bindelta-*.tar.xz
     sudo mv bindelta-*/bindelta /usr/local/bin/
     ```
   - **Windows:** Extract the `.zip` archive, then run `bindelta.exe` directly or add its folder to your User `PATH` environment variable.

   Each archive includes a matching `.sha256` checksum file (and a combined `sha256.sum`) on the Releases page if you want to verify download integrity.

### Verify Installation

```sh
bindelta --version
```

---

## Usage

Compare any two files by passing them as arguments:

```sh
bindelta original.bin modified.bin
```

If a filename begins with `-`, separate options from file paths with `--`:

```sh
bindelta -- -left.bin -right.bin
```

When run in an interactive terminal, `bindelta` opens its full-screen viewer and jumps straight to the first difference. When piped or redirected (for example, `bindelta a.bin b.bin | less -R`), it renders a single static frame sized to your terminal (or `COLUMNS`/`LINES`).

### Options

| Flag              | Description                             |
| :---------------- | :-------------------------------------- |
| `-h`, `--help`    | Print usage information and keybindings |
| `-V`, `--version` | Print the installed version             |

---

## Keybindings

| Action                            | Keys / Mouse                                                                                     |
| :-------------------------------- | :----------------------------------------------------------------------------------------------- |
| Move cursor up / down one row     | <kbd>↑</kbd> / <kbd>↓</kbd> or <kbd>k</kbd> / <kbd>j</kbd>                                       |
| Move cursor left / right one byte | <kbd>←</kbd> / <kbd>→</kbd> or <kbd>h</kbd> / <kbd>l</kbd>                                       |
| Select a byte directly            | Left-click any hex or ASCII byte in either pane                                                  |
| Scroll viewport up / down         | Mouse scroll wheel                                                                               |
| Scroll up / down one page         | <kbd>PgUp</kbd> / <kbd>PgDn</kbd> or <kbd>Ctrl</kbd>+<kbd>U</kbd> / <kbd>Ctrl</kbd>+<kbd>D</kbd> |
| Jump to start / end of file       | <kbd>g</kbd> / <kbd>Home</kbd> and <kbd>G</kbd> / <kbd>End</kbd>                                 |
| Jump to next / previous diff hunk | <kbd>n</kbd> / <kbd>Tab</kbd> and <kbd>p</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd>                 |
| Swap left and right files         | <kbd>s</kbd> or click <kbd>⇄</kbd> between the pane headers                                      |
| Find string in open files         | <kbd>/</kbd> or <kbd>Ctrl</kbd>+<kbd>F</kbd> (<kbd>Tab</kbd> toggles `BOTH`/`LEFT`/`RIGHT`, <kbd>↑</kbd>/<kbd>↓</kbd> steps matches, <kbd>Enter</kbd> jumps, <kbd>Esc</kbd> cancels) |
| Jump to next / previous match     | <kbd>]</kbd> / <kbd>[</kbd>                                                                      |
| Clear active search / Quit        | <kbd>Esc</kbd> (clears active search, or quits), <kbd>q</kbd>, or <kbd>Ctrl</kbd>+<kbd>C</kbd>   |

---

## Understanding the Interface

- **Summary Bar (top):** Shows overall byte similarity, total changed bytes (`Δ`), file size difference, and hunk counts by category:
  - `MOD` — Modified binary bytes
  - `STR` — Changes consisting of printable ASCII text
  - `ADD` — Extra bytes present only in the right file
  - `DEL` — Bytes present only in the left file
- **Left & Right Panes (center):** Display hex offsets, raw bytes, and printable ASCII side by side. The pane footers display each file's **Shannon entropy** (`H=0.00–8.00` bits/byte, useful for spotting compressed or encrypted data) and **FNV-1a 32-bit hash** (`#XXXXXXXX`).
- **Cursor Inspector (bottom):** Shows the active offset, left-to-right byte transition, `XOR` delta with differing bit count, and little-endian `u16le` / `u32le` integer interpretations starting at the cursor.

---

## Building from Source

<details>
<summary>For developers and contributors (requires Rust, edition 2024)</summary>

```sh
git clone https://github.com/wardog1uk/bindelta.git
cd bindelta
cargo install --path .
```

Or run the development checks:

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

</details>

---

## License

`bindelta` is licensed under the [GNU General Public License v3.0](LICENSE).
