# bindelta

A console-based binary file diff viewer that compares two files side by side in an interactive terminal or static frame.

## Language

**Alignment**:
A run-length mapping of unified viewing slots onto left and right file byte offsets, pairing matching or modified runs and marking inserted or deleted gaps so shifted blocks resynchronize.
_Avoid_: shift table, edit map

**Diff Mode**:
The comparison strategy used to construct a **Diff Report**: strict offset-to-offset (`Offset`) or sequence-aligned (`Aligned`).
_Avoid_: comparison mode, align flag

**Diff Report**:
The computed byte-level comparison of two binary files, holding file metadata, summary statistics, and grouped **Hunk**s.
_Avoid_: diff result, comparison model

**Hunk**:
A contiguous span of differing bytes in a **Diff Report**, classified as a modification, string change, addition, or deletion.
_Avoid_: diff block, change range

**Offset Inspection**:
The byte-level comparison snapshot at a single offset in a **Diff Report**, including paired bytes, XOR/bit delta, little-endian integer views, and containing **Hunk**.
_Avoid_: inspector model, cursor info

**Terminal**:
The host console that supplies viewport dimensions, receives rendered output, and delivers user input and resize events.
_Avoid_: TTY backend, console driver, IO layer

**Terminal Session**:
An interactive viewing run that connects a **Terminal** to a **Viewer**, delivering user input and resize events and flushing frame updates until exit.
_Avoid_: event loop, interactive runner

**Viewer**:
The presentation state for a **Diff Report**, holding cursor position, viewport dimensions, and rendered output.
_Avoid_: app state, UI renderer, dashboard
