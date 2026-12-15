### Fixed

- `--target web-runtime`: `fetch` works under the Node host and reports Node's system error codes, and a standard stream is a terminal only when it really is one, so `console.clear()` writes nothing into a pipe or a page.
- `--target web-runtime`: a response that arrives while the event loop is idle wakes it at once instead of after up to a second; a synchronous sleep still lasts its full time.
- `--target web-runtime`: under the Node host a `fetch` failure whose cause carries no code (`redirect: 'error'` on a redirect, the redirect limit) keeps that absence instead of reporting `ERR_WEB_FETCH`.
