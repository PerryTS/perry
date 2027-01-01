A `gc()` no longer reads the frame that receives its own result as roots: what the `gc()` before it had left there could keep one dead object, and everything it named, for the life of the program.
