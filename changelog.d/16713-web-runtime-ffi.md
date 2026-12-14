`declare function` imports now work on `--target web-runtime`: the page provides them in
`globalThis.__ffiImports`. A function the page does not provide throws a `TypeError`.
