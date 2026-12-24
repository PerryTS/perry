// JSON.stringify tells an object that contains itself from one made while an outer one is being written.
const churn = (n: number) => { let last: any; for (let i = 0; i < n; i++) last = { i, a: [i, i + 1], s: "t" + i }; return last; };
const fresh = (depth: number): any => ({ depth, get next() { churn(4000); return depth > 0 ? fresh(depth - 1) : null; }, list: [depth] });
const attempt = (name: string, f: () => any) => { let r; try { r = f(); } catch (e: any) { r = e.name + ": " + String(e.message).split("\n")[0]; } if (typeof r === "string" && r.length > 200) { let h = 0; for (let i = 0; i < r.length; i++) h = (h * 31 + r.charCodeAt(i)) | 0; r = r.length + " " + h + " " + r.slice(0, 40); } console.log(name + ":", r); };
const forms: Record<string, (v: any) => any> = { plain: (v) => JSON.stringify(v), indent: (v) => JSON.stringify(v, null, 1), function: (v) => JSON.stringify(v, (_k, x) => x), list: (v) => JSON.stringify(v, ["depth", "next", "list", "in", "0", "self"]) };
for (const [n, f] of Object.entries(forms)) {
  attempt(n + ", fresh objects", () => { let bad = 0; let s = ""; for (let i = 0; i < 40; i++) { s = f(fresh(12)); if (!s.includes('"depth"')) bad++; } return bad + " " + s; });
  attempt(n + ", fresh objects in arrays", () => f([fresh(6), [fresh(6), [fresh(6)]]]));
  attempt(n + ", toJSON", () => { const make = (d: number): any => ({ d, in: { toJSON() { churn(4000); return d > 0 ? make(d - 1) : [d]; } } }); return f(make(20)); });
  attempt(n + ", arrays from toJSON", () => { const make = (d: number): any => [d, { toJSON() { churn(4000); return d > 0 ? make(d - 1) : [d]; } }]; return f(make(20)); });
  attempt(n + ", proxy", () => { const make = (d: number): any => new Proxy({ depth: d, next: null } as any, { get(t, k) { if (k === "next") { churn(2000); return d > 0 ? make(d - 1) : null; } return t[k]; } }); return f(make(10)); });
  attempt(n + ", contains itself", () => { let reads = 0; const o: any = { get self() { reads++; churn(4000); return o; } }; let r; try { r = f(o); } catch (e: any) { r = e.name; } return n === "plain" ? r : r + " " + reads; });
  attempt(n + ", array contains itself", () => { let reads = 0; const a: any[] = [{ get in() { reads++; churn(4000); return a; } }]; let r; try { r = f(a); } catch (e: any) { r = e.name; } return r + " " + reads; });
  for (const more of [0, 1, 100, 3000]) attempt(n + ", array grows by " + more + " and contains itself", () => { let calls = 0; const a: any[] = [1, { toJSON() { calls++; for (let i = 0; i < more; i++) a.push(i); return a; } }]; let r; try { r = f(a); } catch (e: any) { r = e.name; } return r + " " + calls; });
  attempt(n + ", inner arrays grow", () => { let calls = 0; const a: any[] = [], b: any[] = [a]; a.push(3, { toJSON() { calls++; for (let i = 0; i < 100; i++) { b.push(i); a.push(i); } return calls < 5 ? b : 0; } }); let r; try { r = f([[b]]); } catch (e: any) { r = e.name; } return r + " " + calls; });
  attempt(n + ", grown, used twice", () => { let calls = 0; const a: any[] = [2]; const grow = { toJSON() { calls++; for (let i = 0; i < 100; i++) a.push(i); return "g"; } }; return f([a, grow, a, [a, [a]]]) + calls; });
  attempt(n + ", plain cycles", () => { const a: any[] = [1]; a.push(a); const b: any[] = [[2]]; b[0].push({ in: b }); const o: any = { in: [] }; o.in.push([o]); const twice = [7]; return [a, b, o, [twice, [twice], { in: twice }, twice]].map((v) => { try { return String(f(v)).replace(/\s/g, ""); } catch (e: any) { return e.name; } }).join(" "); });
  attempt(n + ", deep", () => { let v: any = { depth: 0 }; for (let i = 1; i < 300; i++) { const inner = v; v = i % 10 ? { depth: i, next: inner } : { depth: i, get next() { churn(500); return inner; } }; } return f(v); });
  attempt(n + ", after an error", () => { const o: any = { get self() { churn(500); throw new EvalError("own"); } }; let r = ""; for (let i = 0; i < 3; i++) try { f([o, [o]]); } catch (e: any) { r += e.name; } return r + f([o === o, 1]); });
}
// The same through a replacer function: element 1 becomes the array it is in.
for (const indent of [undefined, 1]) for (const more of [0, 100]) attempt("replacer grows by " + more + ", indent " + indent, () => { let calls = 0; const a: any[] = [1, 2]; let r; try { r = JSON.stringify(a, (k, v) => { if (k !== "1") return v; calls++; for (let i = 0; i < more; i++) a.push(i); return a; }, indent); } catch (e: any) { r = e.name; } return r + " " + calls; });
export {};
