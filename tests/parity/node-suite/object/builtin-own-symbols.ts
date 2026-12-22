function symbols(keys: any[]): string {
  const own = keys.filter(k => typeof k === "symbol");
  const suffix = keys.slice(keys.length - own.length);
  if (!own.every((k, i) => k === suffix[i])) return "interleaved";
  return own.map(k => k.description).join(",");
}
function inspect(name: string, value: any) {
  try {
    const own = Object.getOwnPropertySymbols(value);
    const keys = Reflect.ownKeys(value);
    const descs = Object.getOwnPropertyDescriptors(value);
    const flags = own.map(k => {
      const d = Object.getOwnPropertyDescriptor(value, k)!;
      return [typeof d.get === "function" ? "get" : typeof d.value, d.writable ? "w" : "-", d.enumerable ? "e" : "-", d.configurable ? "c" : "-"].join("");
    });
    console.log(name, symbols(own), symbols(keys), symbols(Reflect.ownKeys(descs)), flags.join(","));
  } catch (e: any) {
    console.log(name, e.name);
  }
}
inspect("Object.prototype", Object.prototype);
inspect("Function.prototype", Function.prototype);
inspect("Array.prototype", Array.prototype);
inspect("String.prototype", String.prototype);
inspect("Symbol.prototype", Symbol.prototype);
inspect("Date.prototype", Date.prototype);
inspect("Number.prototype", Number.prototype);
inspect("Boolean.prototype", Boolean.prototype);
inspect("BigInt.prototype", BigInt.prototype);
inspect("RegExp.prototype", RegExp.prototype);
inspect("Map.prototype", Map.prototype);
inspect("Set.prototype", Set.prototype);
inspect("WeakMap.prototype", WeakMap.prototype);
inspect("WeakSet.prototype", WeakSet.prototype);
inspect("Promise.prototype", Promise.prototype);
inspect("ArrayBuffer.prototype", ArrayBuffer.prototype);
inspect("SharedArrayBuffer.prototype", SharedArrayBuffer.prototype);
inspect("DataView.prototype", DataView.prototype);
inspect("Uint8Array.prototype", Uint8Array.prototype);
inspect("Iterator.prototype", Iterator.prototype);
inspect("Error.prototype", Error.prototype);
inspect("WeakRef.prototype", WeakRef.prototype);
inspect("FinalizationRegistry.prototype", FinalizationRegistry.prototype);
inspect("Array", Array);
inspect("Map", Map);
inspect("Set", Set);
inspect("RegExp", RegExp);
inspect("Promise", Promise);
inspect("ArrayBuffer", ArrayBuffer);
inspect("SharedArrayBuffer", SharedArrayBuffer);
inspect("Uint8Array", Uint8Array);
inspect("Math", Math);
inspect("JSON", JSON);
inspect("Reflect", Reflect);
inspect("TypedArray.prototype", Object.getPrototypeOf(Uint8Array.prototype));
inspect("TypedArray", Object.getPrototypeOf(Uint8Array));
inspect("ArrayIterator", Object.getPrototypeOf([].values()));
inspect("MapIterator", Object.getPrototypeOf(new Map().keys()));
inspect("SetIterator", Object.getPrototypeOf(new Set().values()));
inspect("StringIterator", Object.getPrototypeOf(""[Symbol.iterator]()));
function* gen() {}
async function* asyncGen() {}
inspect("Generator", Object.getPrototypeOf(gen.prototype));
inspect("AsyncGenerator", Object.getPrototypeOf(asyncGen.prototype));
inspect("AsyncIterator", Object.getPrototypeOf(Object.getPrototypeOf(asyncGen.prototype)));
async function asyncFn() {}
inspect("GeneratorFunction.prototype", Object.getPrototypeOf(gen));
inspect("AsyncFunction.prototype", Object.getPrototypeOf(asyncFn));
inspect("AsyncGeneratorFunction.prototype", Object.getPrototypeOf(asyncGen));
inspect("RegExpStringIterator", Object.getPrototypeOf("ab".matchAll(/./g)));
inspect("IteratorHelper", Object.getPrototypeOf(Iterator.from([1]).map(x => x)));
inspect("DisposableStack.prototype", DisposableStack.prototype);
inspect("AsyncDisposableStack.prototype", AsyncDisposableStack.prototype);
inspect("Intl.Collator.prototype", Intl.Collator.prototype);
inspect("Intl.DateTimeFormat.prototype", Intl.DateTimeFormat.prototype);
inspect("Intl.NumberFormat.prototype", Intl.NumberFormat.prototype);
