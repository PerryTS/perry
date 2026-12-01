GC: a minor collection rewrites the string keys of a prototype-chain descriptor when their atoms move, so a lookup by the moved atom no longer misses (#15618).
