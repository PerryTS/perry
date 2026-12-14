// Regression tests: TextDecoder / TextEncoder registry handles on type-erased receivers.
const td: any = new (globalThis as any).TextDecoder("latin1");
console.log(td.encoding);
const bound = td.decode.bind(td);
console.log(bound(new Uint8Array([0xe9])));
