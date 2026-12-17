'use strict';
// R-CJS-FLAT fixture: a required library module (AWFY som.js shape).
class Vector {
  constructor(n) { this.items = new Array(n || 0); this.n = 0; }
  append(x) { this.items[this.n++] = x; return this; }
  size() { return this.n; }
  at(i) { return this.items[i]; }
}
let created = 0;
function count() { created += 1; return created; }
exports.Vector = Vector;
exports.count = count;
exports.created = () => created;
