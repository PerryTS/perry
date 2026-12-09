`--target web`: private members (`this.#x`, `this.#m()`, private accessors and statics, `#x in o`) read, write and check their brand, throwing Node's TypeError for a receiver without the element; a private field is no longer listed by `Object.keys`, `JSON.stringify`, spread or `for...in`; a private field without an initializer is installed on instances of a class with no constructor, and an `Error` subclass with no declared constructor passes its arguments to `Error` also when it declares fields (#15928).

`--target web`: `++` and `--` on a private accessor (`get #x()` / `set #x(v)`) read through the getter and write through the setter (#15959).

`--target web`: a subclass that declares a private field or method its parent also declares has its own element instead of sharing the parent's (#15960).
