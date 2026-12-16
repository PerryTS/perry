- **Callback arguments in whole-program analysis.** When a built-in supplies
  the complete list, missing parameters now receive `undefined`. For example,
  `setTimeout(resolve, 1)` resolves without a value, while
  `setTimeout(resolve, 1, value)` forwards `value`. This lets the compiler
  omit unused runtime features such as Temporal while keeping values from
  other calls, defaults and unresolved argument lists.
