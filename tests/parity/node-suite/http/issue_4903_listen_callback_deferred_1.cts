// Regression test for #4903: the `listen(port, cb)` callback (and the `'listening'` emit) must fire
// on a later event-loop tick, after the current synchronous script segment finishes — never
// synchronously from inside `listen()`. Pre-fix, the canonical Node corpus shape `const server = ...
// The chained corpus shape: the listen callback must see `server` already assigned (deferred emit),
// `server.address()` must return a real `{ address, family, port }`, and a full request round-trip
// must work with `this` bound to the server inside the request handler.
const http = require('http');
const server = http.createServer(function (req: any, res: any) {
  // #4903 — `'request'` listeners run with `this` = server.
  console.log('handler-this-port-matches', (this as any).address().port === server.address().port);
  res.end('ok');
}).listen(0, function () {
  // Pre-fix this line printed `undefined` (callback ran before assignment).
  console.log('cb-sees-server', typeof server);
  const addr = server.address();
  console.log('addr', typeof addr, addr.family, typeof addr.port, addr.port > 0);
  // `this` inside the listen callback is also the server.
  console.log('cb-this-port-matches', (this as any).address().port === addr.port);
  http.get({ port: addr.port, path: '/' }, (res: any) => {
    let body = '';
    res.on('data', (c: any) => { body += c; });
    res.on('end', () => {
      console.log('body', body);
      server.close();
    });
  });
});
// Must print BEFORE the listen callback: the emit is deferred to a later tick.
console.log('sync-after-listen');
