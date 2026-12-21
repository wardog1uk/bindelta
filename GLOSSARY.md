# bindelta

A console-based binary file diff viewer that compares two files side by side in an interactive terminal or static frame.

## Language

**Terminal**:
The host console that supplies viewport dimensions, receives rendered output, and delivers user input and resize events.
_Avoid_: TTY backend, console driver, IO layer

**Terminal Session**:
An interactive viewing run that connects a **Terminal** to a **Viewer**, mapping user input into navigation actions and flushing updates until exit.
_Avoid_: event loop, interactive runner

**Viewer**:
The diff presentation state for a pair of binary files, holding cursor position, viewport dimensions, and rendered output.
_Avoid_: app state, UI renderer, dashboard
