// one site, a function and Reflect as receivers.
function add(a: any, b: any) { return String(a) + String(b); }
function go(r: any, ...a: any[]) { return r.apply(a[0], a[1], a[2]); }
console.log(go(add, null, [1, 2]));
console.log(go(Reflect, add, null, [3, 4]));
