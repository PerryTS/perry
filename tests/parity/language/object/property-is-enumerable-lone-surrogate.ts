// A key that is a lone surrogate is an ordinary key.
const o: any = { ["\ud800"]: 1, ["a\udc00b"]: 2, plain: 3 };
Object.defineProperty(o, "\udbff", { value: 1, enumerable: false });
const inherits = Object.create(o);
for (const key of ["\ud800", "a\udc00b", "\udbff", "\ud801", "plain"]) {
  const code = [...key].map((c) => c.codePointAt(0)!.toString(16)).join(" ");
  console.log(
    code,
    o.propertyIsEnumerable(key),
    Object.hasOwn(o, key),
    Object.getOwnPropertyDescriptor(o, key)?.enumerable,
    inherits.propertyIsEnumerable(key),
    new Proxy(o, {}).propertyIsEnumerable(key),
  );
}
delete o["\ud800"];
console.log("deleted", o.propertyIsEnumerable("\ud800"));
class C {
  ["\ud800"] = 1;
}
console.log("instance", new C().propertyIsEnumerable("\ud800"));
