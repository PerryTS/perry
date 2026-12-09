// parity-node-argv: --expose-gc
// A WeakRef keeps its target in the internal slot [[WeakRefTarget]]
// (ECMA-262 26.1.3) and owns no property, whichever way it was constructed.
declare function gc(): void;

const target = { name: "kept" };
const W = WeakRef;
const direct = new WeakRef(target);
const aliased = new W(target);

function forIn(value: object): string[] {
  const keys: string[] = [];
  for (const key in value) keys.push(key);
  return keys;
}

function report(label: string, ref: WeakRef<object>): void {
  console.log(label, "keys", JSON.stringify(Object.keys(ref)));
  console.log(label, "for-in", JSON.stringify(forIn(ref)));
  console.log(label, "json", JSON.stringify(ref));
  console.log(label, "nested json", JSON.stringify({ ref }));
  console.log(label, "names", JSON.stringify(Object.getOwnPropertyNames(ref)));
  console.log(label, "symbols", Object.getOwnPropertySymbols(ref).length);
  console.log(label, "string", String(ref), `${ref}`, "" + ref);
  console.log(label, "tag", Object.prototype.toString.call(ref));
  console.log(label, "proto", Object.getPrototypeOf(ref) === WeakRef.prototype);
  console.log(label, "instanceof", ref instanceof WeakRef);
  console.log(label, "deref", ref.deref() === target);
}

// The by-name forms, read where the static type is known.
console.log("direct keys", JSON.stringify(Object.keys(direct)));
console.log("direct json", JSON.stringify(direct));
console.log("direct string", String(direct), `${direct}`);
console.log("aliased keys", JSON.stringify(Object.keys(aliased)));
console.log("aliased json", JSON.stringify(aliased));
console.log("aliased string", String(aliased), `${aliased}`);

report("direct", direct);
report("aliased", aliased);

// An own property added by the program is the only own key.
(direct as any).extra = 1;
console.log("extra keys", JSON.stringify(Object.keys(direct)));
console.log("extra json", JSON.stringify(direct));
console.log("extra deref", direct.deref() === target);

// A live target survives collection.
function churn(count: number): void {
  let junk: object[] = [];
  for (let i = 0; i < count; i++) {
    junk.push({ i, payload: "weakref-slot-" + i });
    if (junk.length > 64) junk = [];
  }
}
for (let i = 0; i < 3; i++) {
  churn(20_000);
  gc();
}
console.log("after gc direct", direct.deref() === target, direct.deref()?.name);
console.log("after gc aliased", aliased.deref() === target, aliased.deref()?.name);
console.log("after gc keys", JSON.stringify(Object.keys(direct)), JSON.stringify(Object.keys(aliased)));
