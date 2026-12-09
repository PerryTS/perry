- **`util.inspect` of a URLSearchParams.** `util.inspect`, `console.log` and
  `format("%o")` printed a `URLSearchParams`, its `keys()`/`values()`/
  `entries()` iterators and a `class X extends URLSearchParams` instance as
  `{}` (or only the subclass's own fields), so logged query parameters looked
  empty. They now print Node's forms: `URLSearchParams { 'a' => '1' }`,
  `URLSearchParams {}`, `X { 'a' => '1' }`, and
  `URLSearchParams Iterator { 'a', 'b' }` over the pairs an iterator has yet
  to yield, breaking onto one entry per line where Node does.
