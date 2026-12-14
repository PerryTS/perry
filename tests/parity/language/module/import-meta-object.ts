// `import.meta` (ECMA-262 13.3.12.1; Node 24+): one null-prototype object per
// module with the own enumerable keys dirname, filename, main, resolve, url.
const meta: any = import.meta;
console.log(JSON.stringify(Object.keys(meta)));
console.log(Object.getPrototypeOf(meta) === null, meta === import.meta);
for (const k of Object.keys(meta)) console.log(k, typeof meta[k]);
console.log(meta.url === import.meta.url, meta.filename === import.meta.filename);
console.log(meta.main, typeof meta.resolve);
function inner() { return import.meta; }
console.log(inner() === meta);
const { url, dirname } = import.meta;
console.log(url.startsWith("file://"), dirname === meta.dirname);
