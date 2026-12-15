// Computed store keys whose operator fixes a non-string type: no "__proto__" guard needed.
const o: any = {};
let p = 0;
const s = "__pro" + "to__x";
o[p++] = "a"; o[p++] = "b"; o[++p] = "c"; o[p--] = "d";
o[-p] = "neg"; o[~p] = "bitnot"; o[+s] = "nan";
o[p < 5] = "lt"; o[p === 2] = "eq";
o[p * 3] = "mul"; o[p - 10] = "sub"; o[p / 4] = "div"; o[p % 2] = "mod"; o[p << 2] = "shl";
o[2n ** 3n] = "big"; let bi = 5n; o[bi++] = "bigupd";
const k: any = { n: 1 }; o[k.n++] = "propupd"; const arr: any[] = [7]; o[arr[0]++] = "idxupd";
console.log(JSON.stringify(Object.keys(o)), JSON.stringify(Object.values(o)));
console.log(Object.getPrototypeOf(o) === Object.prototype, k.n, arr[0], String(bi));
const u = new Uint8Array(8); let q = 0;
for (let i = 0; i < 12; i++) u[q++] = i * 37;
console.log(Array.from(u).join(","), q);
