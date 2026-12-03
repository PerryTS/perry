- **Faster property adds on objects without a literal layout.** When code adds a named property to an
  object created by `Object.create(...)`, `JSON.parse("{}")` or a class constructor past its declared
  fields, the runtime now follows the shape's own record of that step. It no longer goes through the
  global transition cache and re-validates the hit. Sixteen adds on `Object.create(Object.prototype)`
  take 31% fewer instructions (14.8k to 10.3k per object), and one add on `Object.create(P)` takes 20% fewer.
  The macro benchmarks are unchanged or slightly faster (zodwork -0.5%).
