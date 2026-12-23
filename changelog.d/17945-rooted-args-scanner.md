The runtime tests that move objects while a native method reads its arguments
register the scanner of the memoized realm intrinsics, as `gc_init` does. Two of
them failed in an optimized build with debug assertions. Test code only.
