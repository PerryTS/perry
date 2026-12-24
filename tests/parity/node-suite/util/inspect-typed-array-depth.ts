// A typed array below the depth util.inspect shows is only named, unless it is empty.
import { format, inspect } from "node:util";
const arrays = [new Int8Array(2), new Uint8Array(2), new Uint8ClampedArray(2), new Int16Array(2), new Uint16Array(2), new Int32Array(2), new Uint32Array(2), new Float32Array(2), new Float64Array(2), new BigInt64Array(2), new BigUint64Array(2), new Uint8Array(0), new Float64Array(0)];
for (const a of arrays) {
  for (const depth of [0, 1, 2, null]) console.log(depth, inspect({ a }, { depth }), inspect([[a]], { depth }), depth === null ? 0 : inspect({ x: { y: { a } } }, { depth }));
  console.log({ x: { y: { z: a } } }, [[[a]]]);
  console.log(inspect({ a }, { depth: 0, colors: true }), format("%O", { x: { a } }));
}
