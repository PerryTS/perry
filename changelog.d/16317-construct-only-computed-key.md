- **Feature detection accounts for a construct-only function recovered
  through a run-time key.** A function only ever called with `new` keeps a
  fresh `this`, so feature detection treats its sloppy `this` as never being
  the global object. Reading its instance
  through a key assembled at run time (`new F()["constr" + "uctor"]`, a
  computed destructuring key, `Reflect.get(o, k)`) returns `F`, and a detached
  call of it then saw the global object the analysis had ruled out. Such a read
  now drops the fact for the functions whose instances can reach its receiver
  (also through a method's receiver, an object literal's `__proto__` or a
  logical assignment's old value); an unrelated `arr[i]` elsewhere in the
  module leaves it in place (#15155).
