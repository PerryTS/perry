// Regression tests: TextDecoder / TextEncoder registry handles on type-erased receivers.
const td: any = new (globalThis as any).TextDecoder();
console.log(typeof td.decode);
console.log(typeof td["decode"]);
const key = "dec" + "ode";
console.log(typeof td[key]);
const bound = td.decode.bind(td);
console.log(bound(new Uint8Array([104, 105])));
console.log(td.decode(new Uint8Array([104, 105])));
console.log(td.encoding, td.fatal, td.ignoreBOM);
