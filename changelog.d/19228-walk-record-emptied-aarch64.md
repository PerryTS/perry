On arm64, a loop over a Map no longer crashes: the compiler emptied the loop's record on the stack while it was in use.
