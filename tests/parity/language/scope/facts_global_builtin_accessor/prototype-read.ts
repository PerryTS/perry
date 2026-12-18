// `Map.prototype` reads the prototype of what the getter returns.
const IntrinsicMap = Map;
class AlternateMap { marker = 7; tag(): string { return "alternate"; } }
Object.defineProperty(globalThis, "Map", { get: () => AlternateMap, configurable: true, enumerable: true });
const proto: any = Map.prototype;
console.log(proto === AlternateMap.prototype, proto === IntrinsicMap.prototype);
console.log(typeof proto.tag, typeof proto.get, proto.tag.call(new AlternateMap()));
const viaGlobal: any = (globalThis as any).Map.prototype;
console.log(viaGlobal === AlternateMap.prototype);
