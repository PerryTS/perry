- **`node:crypto` honours the encoding of string data.** `update` of Hash, Hmac,
  Sign and Verify ignored `latin1`, `ascii` and `utf16le`, so digests and
  signatures of such data change to Node's values. Every `update` now rejects an
  `ArrayBuffer` and hex of odd length, and an unknown cipher output encoding
  throws.
- **`Buffer` decodes strings by UTF-16 code unit** in `from`, `alloc`, `write`,
  `fill`, `indexOf` and `byteLength`: `latin1` keeps the low byte of each unit,
  and a lone surrogate is U+FFFD in UTF-8. `buffer.fill(text, encoding)` uses the
  encoding.
- **`util.format("%s")`** prints `1n`, `-0` and `[String: 'x']` as Node does.
