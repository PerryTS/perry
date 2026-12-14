// Regression test for #4903: the `listen(port, cb)` callback (and the `'listening'` emit) must fire
// on a later event-loop tick, after the current synchronous script segment finishes — never
// synchronously from inside `listen()`. Pre-fix, the canonical Node corpus shape `const server = ...
// `'listening'` listeners registered AFTER `listen()` returned must still fire (the emit happens on
// a later tick, as in Node), and listeners registered before `listen()` fire ahead of the listen
// callback.
const http = require('http');
const server = http.createServer();
server.on('listening', () => console.log('pre-listener'));
server.listen(0, () => {
  console.log('listen-cb');
});
server.on('listening', () => {
  console.log('late-listener');
  server.close();
});
console.log('sync-tail');
