// Code run from text the compiler cannot see adds no member to a built-in
// prototype, namespace or constructor: the store throws a TypeError (Node lets
// it through), and what the compiled code reads stays absent. The global object,
// instances and the text's own classes take new members.
const run = (body: string): string => {
  try {
    new Function("give", process.argv[2] || body)([Map.prototype, Object.getPrototypeOf(function* () {})]);
    return "ok";
  } catch (e) {
    return (e as Error).name + ": " + (e as Error).message;
  }
};
const show = (o: object, key: PropertyKey): boolean => Object.prototype.hasOwnProperty.call(o, key);

console.log(run("Map.prototype.foo = function () { return 915; }"));
const foo = (new Map() as any).foo;
console.log(typeof foo);
console.log(run("give[0]['f' + 'oo'] = 1"));
console.log(run("Array.prototype.hasOwnProperty = function () { return 7; }"));
console.log([1, 2].hasOwnProperty("0"));
console.log(run("give[1].call = 1"));
console.log(run("Object.defineProperty(Uint8Array.prototype, 'foo', { value: 1 })"));
console.log(run("Object.assign(RangeError.prototype, { foo: 1 })"));
console.log(run("URL.prototype.__defineGetter__('foo', function () { return 1; })"));
console.log(run("Object.defineProperty.call(Object, Math, 'foo', { value: 1 })"));
console.log(run("Map.bar = 6"), run("Object.baz = 7"));
console.log(run("Array.prototype.push.call(JSON, 1)"), run("Object.assign.bind(null, JSON)({ foo: 1 })"));
console.log(run("Intl.NumberFormat.prototype.foo = 1"), run("Temporal.foo = 1"));
console.log(run("if (Reflect.set(Set.prototype, 'foo', 1)) throw new Error('set')"));
console.log(
  [Map.prototype, Uint8Array.prototype, RangeError.prototype, URL.prototype, Math, JSON, Set.prototype].map((o) => show(o, "foo")).join(),
  show(Map, "bar"),
  show(Object, "baz"),
);

console.log(run("globalThis.fromText = 1"), (globalThis as any).fromText);
console.log(run("var m = [1]; m.foo = 1; function A() {} A.prototype = Object.create(Map.prototype); A.prototype.foo = 2; A.bar = 3; if (new A().foo + m.foo + A.bar !== 6) throw new Error('lost')"));
// Compiled code still adds.
(Map.prototype as any).foo = () => 1;
console.log((new Map() as any).foo());
