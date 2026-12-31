A `node:http` server answers 2 to 3 % more small requests per second: a request
that was read to its end is destroyed in one step. As in Node 26.12.1, an
`IncomingMessage` that is not aborted and gets no error completes its
`_destroy` at once instead of on the next tick; `'close'` still comes later.
