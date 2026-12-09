//! Regression test for #4903: the `listen(port, cb)` callback (and the
//! `'listening'` emit) must fire on a later event-loop tick, after the
//! current synchronous script segment finishes — never synchronously from
//! inside `listen()`. Pre-fix, the canonical Node corpus shape
//! `const server = http.createServer().listen(0, cb)` ran `cb` before
//! `server` was assigned, so `server.address().port` threw
//! "Cannot read properties of undefined (reading 'address')".
//!
//! Also covers the sibling `this`-binding half of the ticket: Node invokes
//! `'listening'` listeners, the listen callback, and `'request'` listeners
//! (including the `createServer(handler)` handler) with `this` bound to the
//! server, so `this.address().port` works inside both.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

/// The chained corpus shape: the listen callback must see `server` already
/// assigned (deferred emit), `server.address()` must return a real
/// `{ address, family, port }`, and a full request round-trip must work with
/// `this` bound to the server inside the request handler.
#[test]
fn listen_callback_is_deferred_and_this_bound() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        r#"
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
"#,
    );
    assert_eq!(
        stdout,
        "sync-after-listen\n\
         cb-sees-server object\n\
         addr object IPv4 number true\n\
         cb-this-port-matches true\n\
         handler-this-port-matches true\n\
         body ok\n",
        "listen callback must fire post-tick with `this` = server, and \
         server.address() must expose the bound ephemeral port"
    );
}

/// `'listening'` listeners registered AFTER `listen()` returned must still
/// fire (the emit happens on a later tick, as in Node), and listeners
/// registered before `listen()` fire ahead of the listen callback.
#[test]
fn late_listening_listener_fires() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        r#"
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
"#,
    );
    assert_eq!(
        stdout, "sync-tail\npre-listener\nlisten-cb\nlate-listener\n",
        "'listening' must emit once on a later tick, in Node's listener order \
         (pre-registered, listen callback, late-registered)"
    );
}
