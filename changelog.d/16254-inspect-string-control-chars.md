`util.inspect` of a string, `%o`, a boxed `String` and a quoted property key write C0 control characters, DEL and U+0080..U+009F as `\xHH` (uppercase hex), with `\b` and `\f` named, as Node does; they were printed raw (#15734). They also pick Node's quote: `"it's"`, and a backtick when the text holds both `'` and `"`.

- **`util.inspect` of a URLSearchParams.** `util.inspect`, `console.log` and
  `format("%o")` printed a `URLSearchParams`, its `keys()`/`values()`/
  `entries()` iterators and a `class X extends URLSearchParams` instance as
  `{}` (or only the subclass's own fields), so logged query parameters looked
  empty. They now print Node's forms: `URLSearchParams { 'a' => '1' }`,
  `URLSearchParams {}`, `X { 'a' => '1' }`, and
  `URLSearchParams Iterator { 'a', 'b' }` over the pairs an iterator has yet
  to yield, breaking onto one entry per line where Node does.
