- **wpfacts: a Promise static called with another constructor returns its
  instance.** `Promise.resolve.call(C, v)`, `Promise.reject.call(C, r)` and
  the combinators called with a constructor `this` other than `Promise`
  return the object `new C(executor)` made, so a method of `C` called on the
  result stays reachable under `PERRY_FACTS_DCE=1`. Tests cover the `drop`
  helper's limit coercion and the rejections the combinators pass to the
  capability's reject function (#16424).
