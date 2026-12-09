- **A run-time key no longer recovers a construct-only function.** A function
  only ever called with `new` keeps a fresh `this`, so feature detection treats
  its sloppy `this` as never being the global object. Reading its instance
  through a key assembled at run time (`new F()["constr" + "uctor"]`, a
  computed destructuring key, `Reflect.get(o, k)`) returns `F`, and a detached
  call of it then saw the global object the analysis had ruled out. Such a read
  now drops the fact for the functions whose instances can reach its receiver;
  an unrelated `arr[i]` elsewhere in the module leaves it in place (#15155).
