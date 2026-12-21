### Performance

- Every compile does less fixed work: the compiler runs about 15% fewer instructions across a sample of 174 test programs. Modules no longer declare runtime functions they do not use, the builtin namespace lookup is a binary search, and Apple targets tag their static layouts from a table instead of unrolled code in `main`.
