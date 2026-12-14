// String methods driven by a regex literal born before the realm global.
const out: string[] = [];
const r = "a1b22c333".replace(/\d+/g, (m: string, off: number) => "<" + m.length + "@" + off + ">");
out.push(r);
const mm = "a1b22c333".match(/\d+/g);
out.push(JSON.stringify(mm));
const one = "key=value".match(/(\w+)=(\w+)/);
out.push(JSON.stringify(one && [one[0], one[1], one[2], one.index]));
const all = [..."x1y2z3".matchAll(/([a-z])(\d)/g)].map((m) => m[1] + m[2] + "@" + m.index);
out.push(all.join(" "));
out.push(JSON.stringify("a, b,c ,d".split(/\s*,\s*/)));
out.push(String("hello world".search(/o\s/)));
out.push("aaa".replace(/a/y, "b"));
out.push("2026-12-12".replace(/(\d+)-(\d+)-(\d+)/, "$3/$2/$1"));
out.push("abc".replace(/(?<first>a)/, "[$<first>]"));
for (const line of out) console.log(line);
