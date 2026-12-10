// Regression tests: Object enumeration + expando properties on Map/Set receivers.
const m: any = new Map([["a", 1], ["b", 2]]);
console.log(JSON.stringify(Object.keys(m)));
console.log(JSON.stringify(Object.values(m)));
console.log(JSON.stringify(Object.entries(m)));
const ks: string[] = []; for (const k in m) ks.push(k);
console.log(JSON.stringify(ks));
const s: any = new Set([1, 2]);
console.log(JSON.stringify(Object.keys(s)));
console.log(JSON.stringify(Object.keys(new Map())));
