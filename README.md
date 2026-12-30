# bindelta

**A fast, interactive side-by-side binary diff viewer for the terminal.**

[![Latest Release](https://img.shields.io/github/v/release/wardog1uk/bindelta?style=flat-square)](https://github.com/wardog1uk/bindelta/releases/latest)
[![License: GPL-3.0](https://img.shields.io/github/license/wardog1uk/bindelta?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-blue?style=flat-square)](https://github.com/wardog1uk/bindelta/releases/latest)

`bindelta` compares two binary files side by side with synchronized hex and ASCII panes, grouped difference hunks, file-level integrity metrics, and a live byte inspector—packaged as a single standalone binary with zero runtime dependencies.

---

## Features

- **Side-by-Side Hex & ASCII Diff** — Synchronized dual panes with color-coded modifications, additions, and deletions, one-key file swapping (`s`), diff-only folded view (`d`), plus a central diff gutter (`≠` for changed rows, `▶` for the active row).
- **Byte Alignment & Shift Handling** — Opt-in sequence alignment (`-a`/`--align` or live `a` toggle) powered by a zero-dependency hybrid engine (prefix/suffix trim, winnowing-minimizer anchor chaining, and bounded linear-space Myers with affine-gap cleanup) that realigns shifted blocks on insertions/deletions with split pane offsets, `··` gap markers, interior `ADD`/`DEL` hunks, and live shift deltas in the inspector.
- **Interactive Spatial Diff Minimap & Hunk Classification** — Color-coded spatial change map across the entire file (`MOD`, `STR`, `ADD`, `DEL`) with a live cursor indicator and click-to-jump scrubbing, plus one-key jumping between grouped hunks.
- **Live String & Wildcard Hex Search** — Press `/` or `Ctrl+F` to incrementally search UTF-8 strings (`[STR]`) or hex byte patterns with `??` wildcards (`[HEX]` via `Ctrl+X`, e.g., `DE AD ?? EF`) across both files or a single file (`LEFT` / `RIGHT`), with highlighted matches and wrap-around jumping.
- **Go-to-Offset & Help Overlay** — Press `:` or `Ctrl+G` to live-jump by hex (`0x1A0`), decimal (`=416`), percentage (`50%`), or hunk number (`h3`), and press `?` anytime for an in-app keybindings & color legend modal.
- **Live Cursor Inspector** — Displays the exact byte offset (hex and decimal), left/right byte values (hex, binary on wide screens, and ASCII), XOR mask with differing bit count and visual 8-bit diff pattern, signed `i16`, and toggleable little/big-endian (`e` or click `[LE]`/`[BE]`) `u16` / `u32` views.
- **High-Performance Zero-Dependency Engine** — Word-chunked (`u64`) streaming diff with O(hunks) memory, fused entropy/FNV-1a hashing, SWAR byte search, and allocation-free ANSI row diffing in a single standalone executable.

---

## Installation

Prebuilt binaries and a one-line shell installer (macOS & Linux) are available on the [GitHub Releases](https://github.com/wardog1uk/bindelta/releases/latest) page.

### Quick Install (macOS & Linux)

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wardog1uk/bindelta/releases/latest/download/bindelta-installer.sh | sh
```

> **Note:** After running the installer, open a new terminal window if `bindelta` is not immediately recognized on your `PATH`.

### Manual Download from Releases

If you are on Windows or prefer to download the binary archive yourself:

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

| Flag              | Description                                                   |
| :---------------- | :------------------------------------------------------------ |
| `-a`, `--align`   | Align shifted byte blocks (prevents cascading diffs on shift) |
| `-h`, `--help`    | Print usage information and keybindings                       |
| `-V`, `--version` | Print the installed version                                   |

---

## Keybindings

| Action                            | Keys / Mouse                                                                                     |
| :-------------------------------- | :----------------------------------------------------------------------------------------------- |
| Move cursor up / down one row     | <kbd>↑</kbd> / <kbd>↓</kbd> or <kbd>k</kbd> / <kbd>j</kbd>                                       |
| Move cursor left / right one byte | <kbd>←</kbd> / <kbd>→</kbd> or <kbd>h</kbd> / <kbd>l</kbd>                                       |
| Select a byte / scrub diff map    | Left-click any hex/ASCII byte or click anywhere on the spatial diff minimap                      |
| Scroll viewport up / down         | Mouse scroll wheel                                                                               |
| Scroll up / down one page         | <kbd>PgUp</kbd> / <kbd>PgDn</kbd> or <kbd>Ctrl</kbd>+<kbd>U</kbd> / <kbd>Ctrl</kbd>+<kbd>D</kbd> |
| Jump to start / end of file       | <kbd>g</kbd> / <kbd>Home</kbd> and <kbd>G</kbd> / <kbd>End</kbd>                                 |
| Jump to next / previous diff hunk | <kbd>n</kbd> / <kbd>Tab</kbd> and <kbd>p</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd>                 |
| Go to offset / percent / hunk     | <kbd>:</kbd> or <kbd>Ctrl</kbd>+<kbd>G</kbd> (`0x1A0`, `=416`, `l0x1A0`, `r=416`, `50%`, `h3`, <kbd>Esc</kbd> cancels) |
| Toggle byte alignment (shifts)    | <kbd>a</kbd>                                                                                     |
| Swap left and right files         | <kbd>s</kbd> or click <kbd>⇄</kbd> between the pane headers                                      |
| Toggle inspector endianness       | <kbd>e</kbd> or click <kbd>[LE]</kbd>/<kbd>[BE]</kbd> in the inspector header                    |
| Toggle diff-only folded view      | <kbd>d</kbd>                                                                                     |
| Find string or hex pattern        | <kbd>/</kbd> or <kbd>Ctrl</kbd>+<kbd>F</kbd> (<kbd>Tab</kbd> scope, <kbd>Ctrl</kbd>+<kbd>X</kbd> `STR`/`HEX` with `??` wildcards, <kbd>↑</kbd>/<kbd>↓</kbd> matches, <kbd>Enter</kbd> jumps, <kbd>Esc</kbd> cancels) |
| Jump to next / previous match     | <kbd>]</kbd> / <kbd>[</kbd>                                                                      |
| Toggle help & color legend modal  | <kbd>?</kbd>                                                                                     |
| Close overlay / Clear / Quit      | <kbd>Esc</kbd> (closes modal, clears active search, or quits), <kbd>q</kbd>, or <kbd>Ctrl</kbd>+<kbd>C</kbd> |

---

## Understanding the Interface

- **Summary Bar (top):** Shows overall byte similarity, a **clickable spatial diff minimap** plotting hunk hotspots and your live cursor position across the file, total changed bytes (`Δ`), file size difference, and hunk counts by category:
  - `MOD` — Modified binary bytes
  - `STR` — Changes consisting of printable ASCII text
  - `ADD` — Extra bytes present only in the right file
  - `DEL` — Bytes present only in the left file
- **Left & Right Panes (center):** Display hex offsets, raw bytes, and printable ASCII side by side. The pane footers display each file's **Shannon entropy** (`H=0.00–8.00` bits/byte, useful for spotting compressed or encrypted data) and **FNV-1a 32-bit hash** (`#XXXXXXXX`).
- **Cursor Inspector (bottom):** Shows the active offset, left-to-right byte transition, `XOR` delta with differing bit count (plus an 8-bit visual diff pattern and signed `i16` on wide terminals), and toggleable little- or big-endian (`[LE]` / `[BE]`) `u16` / `u32` integer interpretations starting at the cursor.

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
