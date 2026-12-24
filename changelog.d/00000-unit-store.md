**Rebuilds skip LLVM for code that did not change.** An edit that changes a whole-program fact used to recompile every
module that fact reaches, although almost all of them produced the same LLVM IR. Finished units are now also cached by the
content of their IR, in normal and `--debug` builds. `--no-cache` turns it off; `PERRY_CHECK_UNIT_CACHE=1` verifies it.
