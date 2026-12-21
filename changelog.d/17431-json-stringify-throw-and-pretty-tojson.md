- **`JSON.stringify` after a throw, and indented `toJSON` results.** A
  replacer, getter or `toJSON` that threw left its call counted and its open
  objects on the cycle stack, so the next `JSON.stringify` of one of them threw
  a false "Converting circular structure to JSON" `TypeError`; the landing pad
  that catches the throw now closes the abandoned call. The indented walk now
  runs a member's `toJSON(key)` before writing the key, so a member whose
  `toJSON` returns `undefined` or a function is omitted instead of printed as
  `null`, and an array member's first element keeps its own `toJSON` (#17144).
