The compiler no longer panics ("matched local bound has storage") on a loop
that hands checked reads to a callback when its bound is an array length, a
uint32 or a BigInt. With a length or a uint32 it gets its fast copies again.
