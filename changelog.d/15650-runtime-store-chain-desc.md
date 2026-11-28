A store of a key the receiver's own layout proves absent now asks its
prototype's chain descriptor (ChainDesc) once, instead of walking the
prototype chain up to six times. Each descriptor entry carries a store byte
(add, reject, accessor pair, walk): an inherited setter is called, a
non-writable or getter-only holder rejects, and a plain miss adds on the
receiver. `defineProperty` and `freeze` on a marked ancestor republish the
byte. Inherited-setter and non-writable stores drop 83-90% of their
instructions.
