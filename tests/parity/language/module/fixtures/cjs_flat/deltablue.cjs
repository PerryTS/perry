'use strict';
// R-CJS-FLAT fixture (AWFY deltablue.js shape): factory classes reading
// module consts, a class extending a required class, a function closing over
// a `let` it writes, a capture-free helper a class calls.
const som = require('./som.cjs');
class Sym {
  constructor(v) { this.v = v; }
  toString() { return 'Sym(' + this.v + ')'; }
}
const REQUIRED = new Sym(0);
const WEAK = new Sym(5);
const K = 3;
let plans = 0;
function nextPlan() { plans += 1; return plans; }
function helper(x) { return x * 2; }
class Strength {
  constructor(s) { this.s = s; }
  stronger(o) { return this.s.v < o.s.v; }
  weight() { return helper(this.s.v) + K; }
}
class Plan extends som.Vector {
  constructor() { super(4); this.id = nextPlan(); }
  describe() { return 'plan#' + this.id + ':' + this.size(); }
}
class Lit { k() { return K; } }
exports.Lit = Lit;
exports.Strength = Strength;
exports.Plan = Plan;
exports.newInstance = () => {
  const p = new Plan();
  p.append(new Strength(REQUIRED)).append(new Strength(WEAK));
  som.count();
  return p;
};
exports.plans = () => plans;
exports.REQUIRED = REQUIRED;
