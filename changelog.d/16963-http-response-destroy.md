`res.destroy()` in a `node:http` server handler now emits `'close'` on the response and the request, and `server.close()` completes afterwards. The process used to stay alive forever.
