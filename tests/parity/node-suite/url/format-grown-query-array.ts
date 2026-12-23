// url.format() of a query whose value is an array: each element once, and
// nothing after the last one, however the array was made or has grown.
import url from "node:url";
import querystring from "node:querystring";

const show = (name: string, query: any) => {
  const text = url.format({ pathname: "/y", query });
  console.log(name, text.length, text.slice(0, 120), text.slice(-12));
};
for (const count of [1, 2, 4, 5, 17, 300]) {
  const text = Array.from({ length: count }, (_, i) => `a=${i}`).join("&");
  show(`querystring.parse ${count}`, querystring.parse(text));
  show(`url.parse ${count}`, url.parse("/x?" + text, true).query);
}
const pushed: number[] = [];
for (let i = 0; i < 40; i++) pushed.push(i);
show("push", { a: pushed, b: "end" });
const unshifted = [1];
for (let i = 0; i < 20; i++) unshifted.unshift(i);
show("unshift", { a: unshifted });
const shrunk = [1, 2, 3, 4, 5, 6];
shrunk.length = 2;
show("shrunk", { a: shrunk });
show("proxy", { a: new Proxy([1, 2, 3], {}) });
show("own length", { a: { length: 3, 0: "x" } });
const filled: any[] = [];
for (let i = 0; i < 100; i++) filled[i] = i;
show("filled by index", { a: filled });
show("holes", { a: [, 1, , 2] });
show("concat", { a: [1, 2].concat([3, 4, 5, 6]) });
show("frozen", { a: Object.freeze([1, 2, 3, 4, 5]) });
class List extends Array {}
show("subclass", { a: List.from([1, 2, 3, 4, 5]) });
show("getAll", { a: new URLSearchParams("a=1&a=2&a=3&a=4&a=5").getAll("a") });
show("two keys", querystring.parse("a=1&a=2&a=3&a=4&a=5&b=x&b=y"));
show("large JSON", JSON.parse(`{"a":[${Array.from({ length: 2000 }, (_, i) => i).join()}]}`));
