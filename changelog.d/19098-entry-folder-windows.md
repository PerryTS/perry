A program compiled with `--source-root-target @entry` has the paths Node shows
on Windows: `\` between the components of `__dirname`, `__filename` and
`require.resolve()`, so a compiled module is found by a path the program joined.
`import.meta.url` is percent-encoded as Node's, on every system and with or
without `@entry`: a space is `%20`, and `#`, `?` and `%` no longer end or
change the path.
