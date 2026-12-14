// Lazy realm step 1 under collection pressure: each family is first observed
// deep inside an allocating loop, after several minor collections, and the
// born family is checked again after many more.
let keep: any = null;
let mapType = "";
let caught = "";
let protoOk = false;
let instOk = false;
let saved: any = null;
let parseSame = false;
for (let i = 0; i < 400000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i === 100000) {
    // Array: first observation is a member lookup on a literal.
    mapType = typeof ([] as any).map;
  }
  if (i === 200000) {
    // TypeError: first observation is a caught throw; the error, the
    // prototype born for it and a fresh object are all young.
    try {
      (keep.missing as any).x;
    } catch (e) {
      const young = { tag: i };
      saved = e;
      caught = (e as any).constructor.name;
      protoOk = Object.getPrototypeOf(e) === TypeError.prototype;
      instOk = e instanceof TypeError && !(young instanceof TypeError);
    }
  }
  if (i === 300000) {
    // Number: the static is the global function itself.
    parseSame = Number.parseFloat === parseFloat;
  }
}
console.log("map", mapType);
console.log("caught", caught, protoOk, instOk);
console.log("after", Object.getPrototypeOf(saved) === TypeError.prototype, saved instanceof TypeError, saved instanceof Error);
console.log("parseFloat", parseSame, Number.parseFloat === parseFloat);
console.log("array", typeof [].map, Object.getPrototypeOf([]) === Array.prototype);
console.log("last", keep.v, keep.s);
