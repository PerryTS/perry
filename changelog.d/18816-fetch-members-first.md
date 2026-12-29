Reading a member of a `Request`, `Response`, `Headers` or `Blob` whose type the compiler does not know asks the Fetch registry first, not the TLS, socket, SQLite and HTTP dispatchers before it.
