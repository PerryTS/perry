fix(wpfacts): the element functions of `Promise.all` and `Promise.allSettled` store a thenable as it is, and a combinator over `[]` reads the `resolve` of its constructor.
