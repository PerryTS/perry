Fixed a compiler failure with `--facts off` for a method call on a new object inside a function, such as `new K().m(1)` where `K` has a number field.
