// A getter installed on the global object under a builtin constructor name:
// `new Map()` reads the binding, which runs the getter.
class AlternateMap { marker = 7; }
Object.defineProperty(globalThis, "Map", { get: () => AlternateMap, configurable: true, enumerable: true });
const alternate: any = new Map();
console.log(alternate.marker);
const viaGlobal: any = new (globalThis as any).Map();
console.log(viaGlobal.marker);
const value: any = Map;
console.log(value === AlternateMap, typeof value);
