- **`server.address()` and the other `http.Server` members after a top-level
  `await`.** The realm declared `http.Server.prototype` with only `constructor`
  and `net.Server.prototype` with only `listen`, though `node:http` and
  `node:net` install `close`, `closeAllConnections`, `closeIdleConnections`,
  `setTimeout`, `address`, `getConnections`, `ref`, `unref` and `listening`
  there. The whole-program facts read each of them on a server from
  `http.createServer` as an absent key, so `const addr = server.address()`
  after an `await` was proven to hold only `undefined` or a Boolean, and
  `!!addr`, `if (addr)` and `addr && addr.port` treated the address object as
  falsy (`server.close()`'s result too). The members are now declared where
  they are installed.
