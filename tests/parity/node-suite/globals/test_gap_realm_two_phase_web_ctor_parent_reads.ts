// A lazy Web constructor's inherited reads before anything births its family:
// `__proto__` is its parent constructor and the parent's statics are reached
// through it, as `Object.getPrototypeOf` already answers.
console.log(CustomEvent.__proto__ === Event, (CustomEvent as any).AT_TARGET);
console.log((MessageEvent as any).NONE, MessageEvent.__proto__ === Event);
console.log((File as any).__proto__ === Blob, (BroadcastChannel as any).__proto__ === EventTarget);
// A function whose [[Prototype]] is another function answers `__proto__` from
// its own link, not from the parent's.
function A() {}
function B() {}
Object.setPrototypeOf(B, A);
console.log((B as any).__proto__ === A, (Int8Array as any).__proto__ === Object.getPrototypeOf(Int8Array));
// A parent's own `__proto__` shadows the accessor; a null link inherits none.
function C() {}
function D() {}
Object.defineProperty(C, "__proto__", { value: 17 });
Object.setPrototypeOf(D, C);
function E() {}
Object.setPrototypeOf(E, null);
console.log((D as any).__proto__, (E as any).__proto__);
