The `perry dev` state session and the web client's interned error names no longer use a raw `thread_local!`, which had left the thread-local policy check red.
