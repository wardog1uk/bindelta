# bindelta

A console-based binary file diff viewer that compares two files side by side in an interactive terminal or static frame.

## Language

**Terminal**:
The host console that supplies viewport dimensions, receives rendered output, and delivers user input and resize events.
_Avoid_: TTY backend, console driver, IO layer

**Terminal Session**:
An interactive viewing run over a **Terminal** that maps user input into navigation actions and keeps the displayed diff synchronized until exit.
_Avoid_: event loop, interactive runner
