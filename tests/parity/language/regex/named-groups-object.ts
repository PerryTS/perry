// #10166: the `groups` object of a match: key order, null prototype, plain own
// data properties, duplicate names, and programs with more or longer names than
// one birth takes.
const s = (v: any): any => JSON.stringify(v, (_, x) => (x === undefined ? "undef" : x));
const show = (n: string, m: any) => { if (!m) return console.log(n, m); const g = m.groups; console.log(n, s([...m]), m.index, m.input, g === undefined ? "none" : [Object.getPrototypeOf(g), Object.keys(g), s(g), s(Object.getOwnPropertyDescriptors(g))].join(" "), m.indices ? s([m.indices, m.indices.groups]) : ""); };
show("one", /(?<x>a)/.exec("ba"));
show("two", /(?<x>a)(?<y>b)?/.exec("a"));
show("order", /(?<z>a)(?<a>b)(?<m>c)/.exec("abc"));
show("proto", /(?<__proto__>a)(?<constructor>b)/.exec("ab"));
show("indices", /(?<x>a)(?<y>b)?(?<w>c)/d.exec("ac"));
show("unicode", /(?<變數>a)(?<é>b)/.exec("ab"));
show("dollar", /(?<$1>a)(?<_>b)/.exec("ab"));
show("long", /(?<abcdefghijklmnopqrstuvwxyz>.{20,})/.exec("0123456789012345678901234567890"));
show("none", /(a)/.exec("a")); show("miss", /(?<x>q)/.exec("a"));
for (const n of [31, 32, 33, 40]) { const m = new RegExp(Array.from({ length: n }, (_, i) => `(?<n${i}>${i % 3 ? "a" : "b"})?`).join("")).exec("ba")!; console.log(n, Object.keys(m.groups!).length, s(m.groups)); }
for (const src of ["(?:(?<x>a)|(?<x>b))(?<y>c)", "(?:(?<x>a)|b(?<x>q)?)"]) try { const r = new RegExp(src, "d"); show("dup " + src, r.exec("bc")); show("dup " + src, r.exec("ac")); } catch (e: any) { console.log(e.name); }
const m = /(?<k>\w+)=(?<v>\w+)/.exec("ab=cd")!; m.groups!.extra = "e"; delete (m.groups as any).k; console.log(s(m.groups), "k" in m.groups!, "toString" in m.groups!);
console.log("ab=cd".replace(/(?<k>\w+)=(?<v>\w+)/, "$<v>=$<k>"), "ab=cd".replace(/(?<k>\w+)=(?<v>\w+)/, (...a: any[]) => s(a[a.length - 1])));
console.log(s([..."a1b2".matchAll(/(?<l>[a-z])(?<d>\d)/g)].map((x) => x.groups)));
let keep: any[] = []; for (let i = 0; i < 60000; i++) { const g = /(?<a>\w+)-(?<b>\w+)/.exec("left" + i + "-right" + i)!.groups; if (i % 5000 === 0) keep.push(g); } console.log(s(keep));
