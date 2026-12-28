// An accessor property without a getter reads undefined (ECMA-262 10.1.8.1 step 6), also as an element an array method
// passes on and as a value Object.values, a spread or Object.assign copies.
const defs: [string, (o: any, k: string) => void][] = [
  ["set", (o, k) => { Object.defineProperty(o, k, { enumerable: true, configurable: true, set(v: any) { } }); }],
];
for (const [name, d] of defs) { const o: any = [1, 2, 3]; d(o, "1"); let r: any = 0; o.forEach((x: any) => { r += x; }); console.log(name, r); }
const P: any = Array.prototype;
{ const o: any = [1, 2, 3]; Object.defineProperty(o, "1", { set(v: any) { } }); let r: any = 0; o.forEach((x: any) => { r += x; }); console.log("set", r, o.reduce((a: any, b: any) => a + b), o.map((x: any) => x + 1)); }
{ const o: any = [1, 2, 3]; Object.defineProperty(o, "1", { get: undefined }); let r: any = 0; o.forEach((x: any) => { r += x; }); console.log("get undefined", r, o.reduceRight((a: any, b: any) => a + b)); }
{ const o: any = [1, 2, 3]; Object.defineProperties(o, { "1": { set(v: any) { } } }); let r: any = 0; o.some((x: any) => { r += x; return false; }); console.log("defineProperties", r); }
{ const o: any = [1, 2, 3]; Reflect.defineProperty(o, "1", { set(v: any) { } }); let r: any = 0; o.every((x: any) => { r += x; return true; }); console.log("Reflect", r); }
{ const o: any = [1, 2, 3]; o.__defineSetter__("1", function (v: any) { }); console.log("__defineSetter__", o.map((x: any) => x + 1), o.flatMap((x: any) => x + 1)); }
{ const o: any = { 0: 1, 2: 3, length: 3, set 1(v: any) { } }; let r: any = 0; P.forEach.call(o, (x: any) => { r += x; }); console.log("literal", r, P.reduce.call(o, (a: any, b: any) => a + b)); }
{ const o: any = [1, 2, 3]; Object.defineProperty(o, "1", { set(v: any) { } }); const c: any = o.slice(); console.log("slice", c[1] + 1, c.map((x: any) => x + 1)); }
{ const o: any = { a: 1, set x(v: any) { } }; let r: any = 0; Object.values(o).forEach((y: any) => { r += y; }); console.log("values", r); }
{ const o: any = { a: 1, set x(v: any) { } }; let r: any = 0; Object.values({ ...o }).forEach((y: any) => { r += y; }); console.log("spread", r); }
{ const o: any = { a: 1 }; Object.defineProperty(o, "x", { enumerable: true, get: undefined }); let r: any = 0; Object.values(Object.assign({}, o)).forEach((y: any) => { r += y; }); console.log("assign", r); }
{ const o: any = { a: 1 }; Object.defineProperty(o, "x", { enumerable: true, get: undefined }); const { a, ...q } = o; let r: any = 0; Object.values(q).forEach((y: any) => { r += y; }); console.log("rest", r); }
{ const o: any = [1, 2, 3]; Object.defineProperty(o, "1", { get() { return 7; }, set(v: any) { } }); let r: any = 0; o.forEach((x: any) => { r += x; }); console.log("both", r); }
