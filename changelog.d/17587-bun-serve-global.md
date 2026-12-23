- **`Bun.serve` runs and answers again.** A program whose server is the free
  `Bun.serve` global aborted with `runtime layout NATIVE_CTOR_EVENT_EMITTER is
  born, but the program's realm does not reach it` at startup (literal port) or
  `NATIVE_CTOR_INCOMING_MESSAGE ...` at its first request. With `import
  "node:http"` added it answered every request with `500 Bun.serve could not
  construct the Request`. A `Bun.serve` call now reaches the node:http
  constructors its server mints, installs the http module as an import would,
  and reads each request's URL, method and headers from the request object.
