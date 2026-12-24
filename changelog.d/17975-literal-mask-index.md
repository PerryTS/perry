Fixed typed-array and buffer accesses whose index is the `&` of two constants, such as `t[32 & 3]`: a write was lost and a read stopped the program.
