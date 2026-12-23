// R-ISET: the summary may be each member (=== and typeof), and a call runs
// the member's own model.
const k: string = Object.keys(JSON.parse('{"assign":1}'))[0];
const g: any = (Object as any)[k];
console.log(g === Object.assign, g === Object.keys, typeof g);
const o = g({}, { a: 1 }, { b: 2 });
console.log(JSON.stringify(o));
const h: any = (Number as any)[Object.keys(JSON.parse('{"isInteger":1}'))[0]];
console.log(h(5), h(5.5), h === Number.isInteger);
