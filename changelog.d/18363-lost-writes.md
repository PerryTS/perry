`fs`: `appendFile` writes streams and iterables and applies `encoding`, `signal` and `flush`; a wrong source, encoding or `flush` is an error instead of a write that is lost; callback `appendFile` refuses an iterable, as Node does; a `flag` such as `"as"` or numeric bits no longer truncates the file; writes to a `FileHandle` go to its position and `close()` waits for them.

`fs` and `zlib`: the async forms hold their input from the call on, so a buffer that is transferred afterwards still gives all its bytes. `zlib` no longer compresses unrelated memory for a detached view.

`stream`, `process.stdin` and `string_decoder`: `setEncoding` keeps a UTF-16 character or a base64 group that is split between chunks, also one whose first bytes arrived before the call, stdin decodes in the encoding that was set, and `StringDecoder` returns a string argument as it is.
