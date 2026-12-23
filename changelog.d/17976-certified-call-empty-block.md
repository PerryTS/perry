Fixed a compiler failure with `PERRY_PROGRAM_FACTS=0` for a method call on a new object inside a function, such as `new K().m(1)` where `K` has a number field.
