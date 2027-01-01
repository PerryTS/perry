const g: any = globalThis;
console.log(Object.prototype.toString.call(globalThis), String(globalThis));
for (const name of ["process", "console", "Intl", "WebAssembly", "crypto", "Math", "JSON"]) {
  console.log(name, Object.prototype.toString.call(g[name]), g[name][Symbol.toStringTag]);
}
console.log(String(process), `${Intl}`, Object.prototype.toString.call(process));
for (const space of [Intl, WebAssembly]) {
  console.log(Object.getOwnPropertyDescriptor(space, Symbol.toStringTag));
}
