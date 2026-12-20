// R-ISET: the union of two namespaces' computed reads; a store reaches the
// members of both and nothing else.
const k: string = Object.keys(JSON.parse('{"isInteger":1}'))[0];
const c = Date.now() > 0;
const g: any = (c ? Number : Math)[k as "max"];
g.tag = () => 5;
console.log((Number.isInteger as any).tag());
console.log(typeof (Math.max as any).tag);
console.log(typeof (String.fromCharCode as any).tag);
console.log(Math.max(3, 4));
