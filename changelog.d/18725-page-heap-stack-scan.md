The garbage collector has a new heap. Objects live in pages of one size class each and are never moved: an object keeps its address for its whole life and grows old in place.

The collector finds the values a running function holds by reading the native stack and the saved registers, and treats every word that names an object as a reference. Compiled code therefore keeps no record of its live values: no root slots, no stack maps, no reload of a value after a call that can collect, and no collection poll in loops.

Programs are smaller and run fewer instructions, most of all in code with many calls and many short-lived objects. Because the scan may take a number for a reference, an object can occasionally stay alive one collection longer than it has to.

A collection owed by memory outside the heap (the bytes of a typed array or Buffer, parsed JSON, native handles) now runs at the next allocation instead of at the next loop poll.

Removed: the copying young collector and the evacuating old collector, the root records and stack maps in compiled code, and the diagnostics that only made sense for moved objects (from-space poisoning, the evacuation verifier).

Stack traces through inlined functions are read from a small section of their own instead of from the stack maps.
