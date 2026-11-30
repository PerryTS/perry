- **Interpreted code rebinds no realm-declared global.** Code run by `eval`,
  `new Function` or `vm` writes the program's globals, never `Object`, `Math`
  or another builtin global, so a realm global read after an interpreter site
  stays exact. Interpreter source sites keep the prototype shadow test.
