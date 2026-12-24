// R-CJS-FLAT: a module with eval makes the program open; behaviour is Node's.
const m = require('./fixtures/cjs_flat/evaluser.cjs');
const db = require('./fixtures/cjs_flat/deltablue.cjs');
console.log(m.two, m.Cls.name, new m.Cls().v, db.newInstance().describe());
