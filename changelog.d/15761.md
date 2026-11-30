- **Family-less class constructors add their keys.** A class without a layout
  family now adds the key on a constructor store to `this`, so `Object.keys`
  and field reads see it. A function-valued `Reflect.construct` newTarget (a
  function declaration or a local holding only a function expression) refuses
  no class, so such classes keep their family.
