On macOS the whole-program analysis needs about a quarter less memory at its
peak for a program that imports zod: the array of its nodes grows in place,
instead of being copied while the old array is still held.
