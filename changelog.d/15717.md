- **Interpreted code is no blocker to fact proving.** Code run by `eval`,
  `new Function` or `vm` never blocks a fact. It writes no builtin or program
  prototype member and withholds no whole-program fact. Program stores stay
  exact.
