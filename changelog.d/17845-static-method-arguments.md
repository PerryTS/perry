### Fixed

- A static method that uses `arguments` gets the right values when it is called through its private name, a string key or a class expression. With a rest parameter beside it, such a call (`C.#m(1, 2)`) crashed.
