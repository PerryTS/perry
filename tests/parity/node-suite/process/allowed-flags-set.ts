import process, { allowedNodeEnvironmentFlags as flags } from "node:process";

const proto = Object.getPrototypeOf(flags);
console.log(flags === process.allowedNodeEnvironmentFlags, flags instanceof Set);
console.log(Object.getPrototypeOf(proto) === Set.prototype, proto.constructor.name);
console.log(proto.constructor.prototype === proto, Object.getPrototypeOf(proto.constructor) === Set);
console.log(Object.getOwnPropertyNames(proto).join(","));
console.log(Object.isFrozen(flags), Object.isFrozen(proto), Object.isFrozen(proto.constructor));
console.log(flags.keys === flags.values, flags[Symbol.iterator] === flags.values);
console.log(flags.has("--inspect"), flags.has("--inspect=9229"), flags.has("trace_warnings"));
console.log(flags.has("--max_old_space_size=512"), flags.has("inspect=1"), flags.has("-r"));
console.log(flags.has("--made-up-option"), flags.has(42 as any));
const original = [...flags];
const visited: string[] = [];
let valid = true;
flags.forEach((value, key, owner) => {
  if (value !== key || owner !== flags) valid = false;
  visited.push(value);
});
console.log(flags.size, visited.length, original.length, valid);
console.log([...new Set(visited)].join(",") === original.join(","));
console.log(flags.entries().next().value?.join(","));
console.log(flags.add("--made-up-option") === flags, flags.delete("--inspect"), flags.clear());
console.log(flags.has("--inspect"), flags.has("--made-up-option"), flags.size);
console.log([...flags].join(",") === original.join(","));
const sizeGetter = Object.getOwnPropertyDescriptor(Set.prototype, "size")!.get!;
console.log(sizeGetter.call(flags), Set.prototype.has.call(flags, "--inspect"));
const context = {};
let calls = 0;
flags.forEach(function (this: object) {
  if (this === context) calls++;
}, context);
console.log(calls);
const custom = new proto.constructor(["--example", "--example"]);
console.log(custom.has("inspect"), custom.has("--example"), custom.size, [...custom].join(","));
