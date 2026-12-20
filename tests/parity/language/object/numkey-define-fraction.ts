// Verify-facts control for R-NUM-KEY: defineProperty under the Number 1.5
// defines the key "1.5" (numkey-wrong names another key: the solver would
// keep the field "1.5" a Number).
class P { "1.5" = 1; name = "p"; }
const p: any = new P();
Object.defineProperty(p, 1.5, { value: "half", writable: true, enumerable: true, configurable: true });
const v = p["1.5"];
console.log(typeof v, v + "!", p.name);
