// What the list of a query holds, and which names and values `get`, `getAll`
// and `has` find in it: every kind of name, value, escape and argument.
const show = (value: unknown) => JSON.stringify(value);
const queries: string[] = [
  "", "?", "&", "&&a=1&&", "a", "a=", "=a", "=", "a=1=2", "??a=1", "a=1&a=2&A=3",
  "a+b=c+d", "%61=%62", "a%20b=c%2Bd", "%=%", "a=%4", "a=%zz&%4g=1", "a=100%25&b=5%", "%E6%97%A5=%E6%9C%AC",
  "日=本", "é=ü&%C3%A9=2", "a=%ff%fe", "a=%F0%9F%98%80", "x=😀", "a=%00b", "a=\u0000b", "a#b=c#d",
  "type=article&limit=20&locale=en&sort=-publishedAt",
  "a-name-longer-than-a-short-string=a value that is longer than a short string",
  "a\ud800=\udc00b", "a=1;b=2", "a[]=1&a[]=2", "constructor=1&__proto__=2&length=3",
];
const names: unknown[] = [
  "", "a", "A", "a b", "b", "%", "%4g", "日", "é", "x", "?a", "a#b", "type", "sort", "limit", "a[]",
  "a-name-longer-than-a-short-string", "a\ufffd", "a\ud800", "constructor", "__proto__", "length",
  undefined, null, 1, true, { toString: () => "a" }, ["a"],
];
for (const query of queries) {
  const params = new URLSearchParams(query);
  console.log(`${show(query)} -> ${show([...params])} ${params.size} ${params}`);
  for (const name of names) {
    const all = params.getAll(name as string);
    const found = params.get(name as string);
    if (params.has(name as string) !== all.length > 0) console.log("has and getAll differ", show(name));
    if (found !== (all.length ? all[0] : null)) console.log("get and getAll differ", show(name));
    if (all.length) console.log(`  ${show(name)}: ${show(found)} ${show(all)} ${params.has(name as string, found!)}`);
  }
}

// The argument's own code runs once, before the list is read.
const params = new URLSearchParams("a=1&b=2");
let calls = 0;
const changing = {
  toString() {
    calls++;
    params.set("b", `changed ${calls}`);
    params.append("c", "new");
    return "b";
  },
};
console.log(params.get(changing as unknown as string), calls, params.toString());
console.log(params.has(changing as unknown as string), calls, params.toString());
for (const bad of [Symbol("s"), { toString() { throw new RangeError("mine"); } }]) {
  try {
    params.get(bad as unknown as string);
  } catch (error) {
    console.log((error as Error).name);
  }
}

// A value found stays what it was when the list changes.
const kept = params.get("a");
params.set("a", "other");
params.delete("b");
console.log(kept, params.get("a"), params.get("b"), params.has("b"));
class Mine extends URLSearchParams {}
const mine = new Mine("a=1&b=%32");
console.log(mine.get("b"), mine.has("a"), mine.has("a", "2"), mine.get("c"), [...mine].length);
const url = new URL("https://example.com/?q=a+b&q=c%20d");
console.log(url.searchParams.get("q"), url.searchParams.getAll("q"));
url.search = "?q=new";
console.log(url.searchParams.get("q"), url.searchParams.has("r"));
