// Regression test for #4858: `String.prototype.match` with a global (`/g`) regex that finds no
// match must return `null` — not a POINTER_TAG-boxed null pointer that compares unequal to `null`
// and segfaults consumers (`JSON.stringify`, `.map`). This was the root cause of the Stripe SDK ...
const a = "abc".match(/x/g);
console.log(a === null, JSON.stringify(a));
const b = "abc".match(/x/);
console.log(b === null, JSON.stringify(b));
const stripe = "/v1/products".match(/\{\w+\}/g);
console.log(stripe === null);
const hit = "a1b2c3".match(/\d/g);
console.log(JSON.stringify(hit));
