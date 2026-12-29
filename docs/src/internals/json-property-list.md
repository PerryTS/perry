# JSON.stringify with a list of keys

The order in which `JSON.stringify(value, ["a", "b"])` reads an object. Read this before you change
`crates/perry-runtime/src/json/replacer/property_list.rs`: a program can observe every step through
getters.

The array is not a filter on the result. It decides **which properties are read**.

1. The names are taken from the array in order, each converted to a string, also the repeated ones.
   A name counts once, at its first place.
2. For each object, one listed property is read and written at a time, in the order of the list. A
   getter that is not in the list never runs, and an empty list reads nothing. All values must not
   be read first: a getter, or a nested object, can change a property that comes later.
3. `toJSON` of a value runs before anything is decided about it. If it returns `undefined`, the
   member is left out, and an array element becomes `null`.
4. The list applies to objects at every depth, not to the elements of arrays.
5. Symbols, functions and `undefined` are left out.
6. If a getter throws, the walk stops and the error goes to the caller.

Every step can run user code and move objects. So the receiver, the current key, the value, the list
and an array being walked are rooted, and each read starts again from the root. A getter can also
make an array grow, so its elements are read through the current header.

More than 1000 levels throw a `RangeError`, in compact output too, before the native stack runs out.

The tests are in `property_list_tests.rs`, beside the code.
