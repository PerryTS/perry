**fix(querystring):** `parse`, `unescape` and `unescapeBuffer` no longer read an argument that is not a string as one; a value that is no buffer is rejected with Node's error.
