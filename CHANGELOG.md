# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0] - 2026-12-30

### Added

- **Byte Alignment & Shift Handling** (`-a`/`--align` CLI flag and live `a` toggle in the interactive viewer) to prevent cascading false diffs when bytes are inserted or deleted:
  - Zero-dependency hybrid sequence alignment engine combining `u64` prefix/suffix trimming, winnowing-minimizer seed-and-extend with $O(A \log A)$ collinear chaining for multi-MiB binaries, and bounded linear-space Myers diff with affine-gap micro-match suppression and substitution pairing for local gaps.
  - Full TUI integration with `[ALIGN]` summary badge, per-pane real file offsets (`····` on all-gap rows), distinct `··` / `·` interior gap markers, interior `ADD`/`DEL` hunks, shift-aware Cursor Inspector (`L@0x... R@0x... (+N)`, `INS+ADD`, `GAP-DEL`), aligned search match merging across shifted regions, side-qualified go-to-offset (`l`/`r` prefixes), and logical cursor preservation across live mode toggles.

### Removed

- Removed the Windows PowerShell installer and its installation instructions from `README.md` (Windows users can install from the prebuilt `.zip` release archive).

## [0.3.1] - 2026-12-26

### Changed

- Improve codebase architecture

### Fixed

- Synced the interactive help modal (`?`) with CLI `--help` usage so all active shortcuts (`Tab`/`Shift+Tab`, `Home`/`End`, diff minimap scrubbing, `]`/`[`, `Ctrl+C`, and `Esc` search-clear precedence) are documented consistently.

## [0.3.0] - 2026-12-26

### Added

- Ability to swap the left and right files in the interactive terminal viewer (`s` or clicking the `⇄` control between the pane headers), flipping directional diff metadata (`ADD`/`DEL` hunks, size delta, cursor inspector values) and keeping active search highlights and scope aligned with the swapped files.
- Interactive **Spatial Diff Minimap** in the Summary card mapping hunk hotspots (`MOD`, `STR`, `ADD`, `DEL`) and live cursor position across the full file, with click-to-jump offset scrubbing.
- **Hex & Wildcard Byte Search** (`[STR]` / `[HEX]` toggle via `Ctrl+X` or clicking the mode pill in the `FIND` bar), supporting hex byte sequences with `??`/`**` wildcards (e.g., `DE AD ?? EF`).
- **Interactive Go-to-Offset** prompt (`:` or `Ctrl+G`) supporting hex (`0x1A0`, `1A0`), decimal (`=256`, `#256`), percentage (`50%`), and 1-based hunk (`h3`) targets with live cursor preview and `Esc` restore.
- **Diff-Only Folded View** (`d`) displaying only changed rows with collapsed `··· N unchanged rows ···` dividers for rapid inspection of large binaries with sparse changes.
- **Endianness Toggle & Upgraded Cursor Inspector** (`e` or clicking `[LE]`/`[BE]` in the inspector title) switching `u16`/`u32` decoding between little-endian and big-endian, plus signed `i16` and an 8-bit visual XOR diff pattern on wide terminals.
- **Interactive Help & Color Legend Modal** (`?`) floating over a dimmed backdrop, dismissible with `?`, `Esc`, `q`, `Enter`, `Space`, or a mouse click.

### Changed

- Major zero-dependency performance overhaul across diffing, search, and rendering:
  - Single-pass 64-byte/`u64` word-chunked `DiffReport::compute` streaming directly into O(hunks) memory with O(1) EOF tail handling (~10–12× faster on 16 MiB files).
  - Fused single-pass unrolled Shannon entropy & FNV-1a 32-bit hashing (~1.4× faster) and 32-byte/SWAR byte search (~5.6× faster).
  - Direct stack-buffered SGR ANSI emission in `Canvas`, zero-allocation hex row painting, and reusable `ScreenGuard` row-patch buffers (~2.0× faster end-to-end full frames including the spatial minimap and upgraded inspector, ~4.2× faster partial row patches).

## [0.2.0] - 2026-12-24

### Added

- Interactive string search in the terminal viewer (`/` or `Ctrl+F`):
  - Incremental live search across both files (`BOTH`) or a single file (`LEFT` / `RIGHT`), switchable via `Tab`/`Shift+Tab` or by clicking the scope badge.
  - Per-pane match highlighting distinguishing the active match from other occurrences while preserving cursor visibility.
  - Wrap-around match jumping (`↑`/`↓` or `Ctrl+P`/`Ctrl+N` while searching, `[`/`]` after confirming), `Esc` to cancel or clear active search, and UTF-8 query input support across Unix and Windows.

## [0.1.1] - 2026-12-23

### Added

- Mouse support in the interactive terminal viewer across Unix and Windows:
  - Left-click any byte in the hex or ASCII panes to move the cursor directly to that offset.
  - Scroll the viewport with the mouse wheel.

### Changed

- Updated `README.md` with release installation instructions, platform download table, and user-facing documentation.

## [0.1.0] - 2026-12-22

### Added

- Initial release of `bindelta`, a zero-dependency console binary file diff viewer written in Rust.
- Side-by-side 24-bit TrueColor hex and ASCII panes with synchronized scrolling and a central diff gutter (`≠`, `▶`).
- Automatic grouping and classification of difference hunks (`MOD`, `STR`, `ADD`, `DEL`) with quick hunk-to-hunk navigation (`n`/`Tab`, `p`/`Shift+Tab`).
- Summary bar showing overall byte similarity, changed byte count, size delta, and per-kind hunk totals, plus per-file Shannon entropy (`H`) and FNV-1a 32-bit hashes.
- Live cursor inspector displaying offset (hex and decimal), left/right byte values, XOR mask with differing bit count, and little-endian `u16`/`u32` views.
- Cross-platform interactive terminal support (Unix and Windows) with live window resize handling, responsive 8/16-byte row layouts, and automatic static frame output when piped or redirected.
- Automated prebuilt binary releases and shell/PowerShell installers via `cargo-dist`.

[Unreleased]: https://github.com/wardog1uk/bindelta/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/wardog1uk/bindelta/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/wardog1uk/bindelta/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/wardog1uk/bindelta/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/wardog1uk/bindelta/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/wardog1uk/bindelta/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/wardog1uk/bindelta/releases/tag/v0.1.0
