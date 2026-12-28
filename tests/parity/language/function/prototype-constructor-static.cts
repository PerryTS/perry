// What the program keeps on a function is reached through the `constructor`
// of its prototype object; the program may replace or delete that property.
let hits: any = 0;
function P() {}
P.make = function (v: any) { hits = 'M' + v; };
(P as any).prototype.constructor.make(9);
console.log(typeof hits, hits + 1);

let own: any = 0, other: any = 0;
function Q(n: any) { own = 'Q' + n; }
function R(n: any) { other = 'R' + n; }
Q.prototype.constructor = R as any;
new (Q as any).prototype.constructor(9);
console.log(own, typeof other, other + 1);

function S(n: any) { own = 'S' + n; }
console.log(S.prototype.constructor === S, delete (S as any).prototype.constructor);
console.log(S.prototype.constructor === Object, typeof new (S as any).prototype.constructor(9), own);

function T() {}
const d: any = Object.getOwnPropertyDescriptor(T.prototype, 'constructor');
console.log(d.value === T, d.writable, d.enumerable, d.configurable, Object.keys(T.prototype).length);
for (const k in new (T as any)()) console.log('key', k);

let listed: any = 0;
function U(n: any) { listed = 'U' + n; }
for (const k of Object.getOwnPropertyNames(U)) if (k === 'prototype') (U as any)[k].constructor(9);
console.log(typeof listed, listed + 1);
