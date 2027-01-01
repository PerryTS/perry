// A store the receiver refuses throws in a module, whatever operator makes it.
const text: any = "abc", num: any = 5, flag: any = true;
const key: any = ["foo", 0][0];
const run = (name: string, f: () => void) => {
  try { f(); console.log(name, "no error"); } catch (e: any) { console.log(name, e.name, e.message); }
};
run("text[key] = 1", () => { text[key] = 1; });
run("text.foo ??= 1", () => { text.foo ??= 1; });
run("text[key] ??= 1", () => { text[key] ??= 1; });
run("text[key] ||= 1", () => { text[key] ||= 1; });
run("text[key] += 1", () => { text[key] += 1; });
run("text[key]++", () => { text[key]++; });
run("text.foo++", () => { text.foo++; });
run("text.foo += 1", () => { text.foo += 1; });
run("num[key] ??= 1", () => { num[key] ??= 1; });
run("num[key] = 1", () => { num[key] = 1; });
run("flag[key] ||= 1", () => { flag[key] ||= 1; });
run("text[0] += 1", () => { text[0] += 1; });
run("text[0]++", () => { text[0]++; });
run("text[7] ??= 1", () => { text[7] ??= 1; });
run("text.length += 1", () => { text.length += 1; });
run("num.foo ||= 1", () => { num.foo ||= 1; });
run("destr", () => { [text[key]] = [1]; });
run("destr2", () => { ({ a: text[key] } = { a: 1 }); });
const fr: any = Object.freeze({ foo: 0, arr: 1 });
run("fr[key] ||= 1", () => { fr[key] ||= 1; });
run("fr[key] += 1", () => { fr[key] += 1; });
run("fr[key]++", () => { fr[key]++; });
const fa: any = Object.freeze([1, 2]); const i: any = [0, "x"][0];
run("fa[i] += 1", () => { fa[i] += 1; });
run("fa[5] ??= 1", () => { fa[5] ??= 1; });
const s: any = Symbol("s"); const sy: any = Symbol("y");
run("text[sy] ??= 1", () => { text[sy] ??= 1; });
run("s[key] ??= 1", () => { s[key] ??= 1; });
run("10n[key] += 1", () => { (10n as any)[key] += 1; });
const g: any = { get foo() { return 0; } };
run("g[key] ||= 1", () => { g[key] ||= 1; });
run("g[key] += 1", () => { g[key] += 1; });
export {};
