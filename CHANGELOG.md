# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Ability to swap the left and right files in the interactive terminal viewer (`s` or clicking the `⇄` control between the pane headers), flipping directional diff metadata (`ADD`/`DEL` hunks, size delta, cursor inspector values) and keeping active search highlights and scope aligned with the swapped files.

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

[Unreleased]: https://github.com/wardog1uk/bindelta/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/wardog1uk/bindelta/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/wardog1uk/bindelta/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/wardog1uk/bindelta/releases/tag/v0.1.0
