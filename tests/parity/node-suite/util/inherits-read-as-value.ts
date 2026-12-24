import * as util from "util";

// Read the native-module callable export AS A VALUE, then invoke indirectly.
const inh: any = (util as any).inherits;

function Base(this: any) {
  if (!(this instanceof Base)) return new (Base as any)();
  this._state = { x: 1 };
}
function Sub(this: any) {
  (Base as any).call(this);
  this._state.y = 2; // mirrors readable-stream's post-super `this._x` writes
}
inh(Sub, Base);

const s: any = new (Sub as any)();

let failures = 0;
if (!(s instanceof Base)) {
  console.log("FAIL: value-read util.inherits did not register the ES5 parent edge");
  failures = failures + 1;
}
if (!s._state || s._state.x !== 1 || s._state.y !== 2) {
  console.log("FAIL: base ctor writes did not persist through the super-chain");
  failures = failures + 1;
}

if (failures !== 0) {
  throw new Error("native-module value-read inherits regression failed");
}
console.log("nm value-read inherits ok");
