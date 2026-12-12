An uncaught exception ends the process the way `process.exit()` and an
unhandled rejection do: without `atexit` handlers and C++ static destructors,
which ran while the program's other threads were still running. An Android
app logged a SIGSEGV after the error report in 2 of 3 runs; the handlers are
the suspected cause, not a confirmed one. Buffered stdout,
stderr and C stdio are flushed first, so no output is lost.
