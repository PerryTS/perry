// A data redefinition of the builtin global: the binding is the defined value.
const IntrinsicMap = Map;
class AlternateMap { marker = 7; }
Object.defineProperty(globalThis, "Map", { value: AlternateMap, writable: true, configurable: true, enumerable: false });
const alternate: any = new Map();
console.log(alternate.marker, Map === (AlternateMap as any), Map.prototype === (AlternateMap.prototype as any));
Object.defineProperty(globalThis, "Map", { value: IntrinsicMap, writable: true, configurable: true, enumerable: false });
const back = new Map([[1, 2]]);
console.log(back.size, back instanceof IntrinsicMap);
