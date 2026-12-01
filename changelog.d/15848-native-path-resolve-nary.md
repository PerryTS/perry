`path.resolve`, `path.posix.resolve` and `path.win32.resolve` read all of their
arguments in one pass from the last to the first, as Node does: an argument on
another win32 drive no longer discards the ones before it, an argument Node
never reads is not validated, and an invalid one is named `paths[i]`.
