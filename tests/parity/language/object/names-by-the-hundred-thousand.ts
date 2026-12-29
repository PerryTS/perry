import qs from "node:querystring";

// Every way to the keys of a large object must find each of them.
const count = 100_000;
for (const prefix of ["", "n"]) {
  const names = Array.from({ length: count }, (_, i) => prefix + (200_000 + i));
  const text = "{" + names.map((name, i) => `"${name}":${i}`).join(",") + "}";
  const body = JSON.parse(text);
  const sum = (o: any) => names.reduce((total, name) => total + Number(o[name]), 0);
  console.log("read", sum(body), body[prefix + "1"], prefix + "300000" in body);
  console.log("assign", sum(Object.assign({}, body)));
  console.log("entries", sum(Object.fromEntries(Object.entries(body))));
  console.log("reviver", sum(JSON.parse(text, (_key, value) => value)));

  const defined: any = {};
  names.forEach((name, value) => {
    Object.defineProperty(defined, name, { value, enumerable: true, configurable: true, writable: true });
  });
  console.log("define", sum(defined));

  const query = names.map((name, i) => `${name}=${i}`).join("&") + `&${names[0]}=again&${names[count - 1]}=again`;
  const parsed = qs.parse(query, "&", "=", { maxKeys: 0 });
  console.log("query", Object.keys(parsed).length, parsed[names[0]], parsed[names[1]], parsed[names[count - 1]]);
}

const groups = Map.groupBy([3, "3", NaN, -0, 0, NaN, 3, undefined, null, undefined], (x) => x);
console.log([...groups]);
console.log(Map.groupBy(Array.from({ length: count }, (_, i) => i), (i) => "g" + (i >> 1)).size);
const source: string[] = [];
JSON.parse('{"a":1,"b":2.50,"a":3e1}', (key, value, context: any) => {
  if (context.source) source.push(key + ":" + context.source);
  return value;
});
console.log(source.join(" "));
