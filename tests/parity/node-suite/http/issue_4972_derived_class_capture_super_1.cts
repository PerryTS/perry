// Regression test for #4972: a derived class with NO user-written constructor whose method bodies
// capture an enclosing-scope local threw "Must call super constructor in derived class before
// accessing 'this'" at construction time (`test-http-client-readable`).
// The corpus shape (`test-http-client-readable`): a no-ctor subclass of a native member base whose
// method captures a module-level binding (`Duplex` via the stream-class destructure alias). Pre-fix
// `new FakeAgent()` threw the derived-ctor TDZ ReferenceError.
const http = require('http');
const Duplex = require('stream').Duplex;

class FakeAgent extends http.Agent {
  createConnection() {
    const s = new Duplex();
    return s;
  }
}

const a = new FakeAgent();
console.log('ctor-ok', typeof a === 'object');
const s = a.createConnection();
console.log('capture-ok', typeof s === 'object');
