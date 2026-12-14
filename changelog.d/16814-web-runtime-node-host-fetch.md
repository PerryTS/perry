### Fixed

- `--target web-runtime`: `fetch` works under the Node host and reports Node's system error codes, and a standard stream is a terminal only when it really is one, so `console.clear()` writes nothing into a pipe or a page.
