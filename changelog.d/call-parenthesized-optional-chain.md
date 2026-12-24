`(o?.m)(x)` calls `m` with `this` = `o` (ECMA-262 13.2.9.2, 13.3.6.2), also for longer chains, private names and tagged templates. A chain that stopped throws a TypeError after the arguments ran.
