// Each evaluation names its own computed members, whatever kind they are.
const make = (k: any) => class { async [k]() { return "async " + String(k); } *[k + "gen"]() { yield k; } get [k + "get"]() { return "get " + k; } plain() { return k; } };
const all = ["a", "b", "c", "d"].map(make);
console.log(all.map((K) => Object.getOwnPropertyNames(K.prototype).sort().join()).join(" | "));
(async () => { for (const [i, k] of ["a", "b", "c", "d"].entries()) { const o: any = new all[i](); console.log(await o[k](), [...o[k + "gen"]()], o[k + "get"], o.plain(), o.zz === undefined); } })();
