const entries = URLSearchParams.prototype.entries;
const url = new URL("/?a=1&b=2", "http://localhost:3000");
const params = url.searchParams;
const first = entries.call(params);
const second = entries.call(params);
const proto = Object.getPrototypeOf(first);
console.log(first !== second, Object.getPrototypeOf(second) === proto);
console.log(Reflect.ownKeys(first).length, JSON.stringify(first.next().value));
Object.defineProperty(first, "extra", { value: 42 });
url.search = "?x=10&x=20";
console.log(JSON.stringify(first.next().value), JSON.stringify([...second]));
console.log(first.next().done, url.searchParams === params);
class Derived extends URLSearchParams {}
const derived = new Derived("k=1&k=2");
console.log(JSON.stringify([...entries.call(derived)]));
