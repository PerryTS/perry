fix(http): a `'data'` or `'readable'` listener, or a `process.nextTick` job,
that throws while the server delivers a request body that came with its head now
stops the parser of the connection, as a throw on a later body packet already
did. Refs #17688.
