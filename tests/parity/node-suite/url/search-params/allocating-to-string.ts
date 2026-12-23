// The names and values are converted before anything is stored, and a
// `toString` that allocates may move the entry list and the strings.
// #17562
const text = (s: string) => ({ toString() { let kept: any[] = []; for (let i = 0; i < 200000; i++) { kept.push({ i, s: s + i }); if (kept.length > 5000) kept = []; } return s; } }) as any;
const p = new URLSearchParams("a=1&b=2");
p.append(text("c"), text("d")); console.log("append", p.has("c"), p.get("c"), p.toString());
p.set(text("a"), text("e")); console.log("set", p.get("a"), p.toString());
p.set(text("f"), text("g")); console.log("set new", p.get("f"), p.toString());
console.log("get", p.get(text("b")), p.getAll(text("c")), p.has(text("f"), text("g")));
p.delete(text("b"), text("2")); console.log("delete", p.toString());
const u = new URL("http://host/?q=0");
u.searchParams.set(text("x"), text("y")); console.log("url set", u.href, u.searchParams.has("x"));
u.searchParams.append(text("x"), text("z")); console.log("url append", u.href, u.searchParams.getAll("x"));
const own = new URLSearchParams([[text("k"), text("v")], [text("l"), text("w")]]); console.log("pairs", own.toString());
