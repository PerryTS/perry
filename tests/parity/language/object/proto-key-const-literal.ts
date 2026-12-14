// DECISIONS 217: a key the compiler knows to be the constant "__proto__" is
// the literal (perry_hir::proto_key): the write runs the __proto__ setter as
// in Node, in the default mode too. Folded concatenation, a module const, a
// function-local const, a const captured by an arrow, Reflect.set with the
// literal key.
const P = { tag: "P" };
const K1 = "__pro" + "to__";
const a: any = {};
a[K1] = P;
console.log("module const concat", a.tag, Object.getPrototypeOf(a) === P);

const K2 = "__proto__";
function viaModuleConst(o: any) { o[K2] = P; return o.tag; }
console.log("module const in function", viaModuleConst({}));

function viaLocalConst() { const k = "__proto__"; const o: any = {}; o[k] = P; return o.tag; }
console.log("function const", viaLocalConst());

function viaCaptured() { const k = "__proto__"; const set = (o: any) => { o[k] = P; }; const o: any = {}; set(o); return o.tag; }
console.log("captured const", viaCaptured());

const r: any = {};
console.log("Reflect.set literal", Reflect.set(r, "__proto__", P), r.tag);
