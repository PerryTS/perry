// `set`, `append` and `delete` edit the list an iterator or a URL already holds.
const params = new URLSearchParams("a=1&b=2&a=3&c=4&a=5");
const entries = params.entries();
console.log(entries.next().value);
params.set("a", "first");
console.log(params.toString(), params.size);
console.log(entries.next().value, entries.next().value, entries.next());

const walked: string[] = [];
const walk = new URLSearchParams("a=1&b=2&c=3&d=4");
for (const [name, value] of walk) {
  walked.push(name + value);
  if (name === "b") walk.delete("a");
  if (name === "d" && walk.size < 6) walk.append("e", value);
}
console.log(walked.join(), walk.toString());

// A copy keeps its own pairs, and a pair handed out is not the stored one.
const source = new URLSearchParams("k=1&k=2");
const copy = new URLSearchParams(source);
source.set("k", "changed");
[...copy][0][1] = "mine";
console.log(source.toString(), copy.toString());

// The list keeps the text a variable had, however it grows afterwards.
const grown = new URLSearchParams();
let text = "a text longer than an inline one ";
for (let i = 0; i < 4; i++) {
  text += "piece " + i;
  grown.append("key", text);
}
grown.set("last", text);
text += "!";
console.log(grown.getAll("key").map((value) => value.length), grown.get("last")!.length);

const url = new URL("https://host/path?x=1&y=2&x=3&z=%7E");
url.searchParams.delete("x", "3");
console.log(url.href);
url.searchParams.delete("absent");
url.searchParams.set("y", "é ~*");
console.log(url.href);
for (const name of [...url.searchParams.keys()]) url.searchParams.delete(name);
console.log(url.href, url.searchParams.size);

// An argument's `toString` edits the list before the method does.
const late = new URLSearchParams("a=1");
late.append({ toString: () => (late.append("inner", "0"), "outer") } as any, "1");
late.set("b", { toString: () => (late.delete("a"), "2") } as any);
console.log(late.toString());
