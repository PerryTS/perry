`request.body` of a `Request` with a text, bytes, `Blob`, `FormData` or `URLSearchParams` body is a `ReadableStream`, as in Node. It was the body as a string. Reading the property again gives the same stream and leaves the body unused, and `text()` and the other body methods, `clone()`, `new Request(request)` and `fetch(request)` still work after it.

`bodyUsed` of a `Blob`, a `File` and a `FormData` is `undefined`, and `"bodyUsed" in` them is `false`. Only `Request` and `Response` have it.
