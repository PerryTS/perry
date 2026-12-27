### The WASI runtime builds again

- The WASI transport counts the event loop's check phases and wakes a waiting request, as the native one does. `fetch()` needs both to use a connection again only after the loop has polled, and without them the WASI runtime did not compile.
