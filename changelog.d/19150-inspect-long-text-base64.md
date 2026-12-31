`util.inspect` and `console.log` of an object show at most 10,000 characters of
a string and name how many follow, as Node 26.12.1 does; `maxStringLength`
changes it. `Buffer.from(text, "base64")` gives Node's bytes for text with
characters above U+00FF.
