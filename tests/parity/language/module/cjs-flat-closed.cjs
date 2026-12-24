// R-CJS-FLAT: in a closed program (no loader capability, no dynamic code)
// every eligible CommonJS module is emitted with its body at module scope,
// no factory. Behaviour is Node's. (No `constructor`/`getPrototypeOf`
// reads: they are loader capability uses and would open the program.)
const db = require('./fixtures/cjs_flat/deltablue.cjs');
const som = require('./fixtures/cjs_flat/som.cjs');
const { Strength, Lit } = db;
const p = db.newInstance();
const q = db.newInstance();
console.log(p.describe(), q.describe(), db.plans(), som.created());
console.log(p.at(0).stronger(p.at(1)), p.at(1).weight(), new Lit().k(), String(db.REQUIRED));
console.log(p instanceof som.Vector, p.at(0) instanceof Strength, Object.keys(db).join(','));
console.log(typeof db.newInstance, typeof Strength, Strength.name, som.Vector.isPrototypeOf(db.Plan), db.Plan.name);
