import { Buffer } from "node:buffer";

// Every Buffer.prototype method's `length`, sorted so the key order of the
// prototype is not part of the assertion.
const proto: any = Buffer.prototype;
const lines: string[] = [];
for (const key of Object.getOwnPropertyNames(proto)) {
  if (key === "constructor") continue;
  const desc = Object.getOwnPropertyDescriptor(proto, key)!;
  if (typeof desc.value === "function") lines.push(key + " " + desc.value.length);
}
lines.sort();
console.log(lines.join("\n"));

console.log("indexOf length:", JSON.stringify(Object.getOwnPropertyDescriptor(proto.indexOf, "length")));
