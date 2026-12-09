Native `path.resolve`, `path.posix.resolve` and `path.win32.resolve` process all of their
arguments in one runtime call, reading them from the last to the first and stopping once
the path is resolved, as Node does (POSIX at the first rooted argument, win32 once it has
both an absolute path and a device): an argument on another win32 drive no longer discards
the ones before it, an argument Node never reads is not validated, and a rejected argument
is named by its index (`paths[1]`). The web and JS targets are unchanged.
