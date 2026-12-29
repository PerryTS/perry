Eight faults that could give a wrong value are fixed: `Buffer.compare(a, b)`
calls the static function and checks both arguments; `length` of a typed array
on another prototype chain; a member of a host object replaced on its interface
prototype; the result of `Reflect.defineProperty`; the `prototype` entry of a
class's own descriptors; `this` in a call of a static field; the keys of a
module namespace whose export has another name; the prototype chain of a native
error instance.
