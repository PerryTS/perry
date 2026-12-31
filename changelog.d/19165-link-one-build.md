Linking: perry takes its runtime from beside the running binary before a `target/release` in the
current directory, and the stdlib only from the directory of that runtime, so two builds are no longer
mixed. If no stdlib lies there, perry warns with the paths and links without it, as before; a program
that relied on a stdlib from another directory may no longer link.

