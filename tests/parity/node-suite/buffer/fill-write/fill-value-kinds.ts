import { Buffer } from "node:buffer";

function fill(label: string, value: any) {
  const b = Buffer.alloc(4, 0xff);
  try {
    b.fill(value);
    console.log(label, b.toString("hex"));
  } catch (e: any) {
    console.log(label, e instanceof TypeError, e.code, b.toString("hex"));
  }
}

fill("constructor", Object);
fill("function", () => 7);
fill("object", {});
fill("array-like", { 0: 42, length: 1 });
fill("array", [3, 5]);
fill("singleton", [23]);
fill("true", true);
fill("false", false);
fill("undefined", undefined);
fill("null", null);
fill("number", -258.9);
fill("huge", 1e21);
fill("NaN", NaN);
fill("Infinity", Infinity);
fill("symbol", Symbol("s"));
fill("bigint", 7n);
fill("string", "42");
fill("empty string", "");
fill("buffer", Buffer.from([1, 2, 3]));
fill("empty buffer", Buffer.alloc(0));
fill("uint8", new Uint8Array([5, 6]));
fill("uint16", new Uint16Array([257, 514]));
fill("data view", new DataView(new Uint8Array([3, 4, 5]).buffer, 1, 2));
fill("array buffer", new ArrayBuffer(4));
let calls = 0;
fill("valueOf", { valueOf() { calls++; return "258"; } });
fill("toString", { toString() { return "13"; } });
fill("primitive", { [Symbol.toPrimitive](hint: string) { console.log(hint); return 260; } });
fill("throws", { valueOf() { throw new TypeError("no byte"); } });
console.log("calls", calls);
const range = Buffer.from([1, 2, 3, 4]);
range.fill(range.subarray(1, 3), 0, 4);
range.fill({ valueOf() { calls++; return 0; } } as any, 2, 2);
console.log("overlap", range.toString("hex"), calls);
