const a: any = new Uint8Array(4);
const seen: string[] = [];
const parent = new Proxy({}, {
  set(t, k, v, r) {
    seen.push(String(k) + "=" + v + "/" + (r === a));
    return k !== "blocked";
  }
});
Object.setPrototypeOf(a, parent);
a.msg = 12;
console.log(Reflect.set(a, "blocked", 2));
for (const k of ["-0", "1.5", "Infinity", "NaN", "4", "1", "01", "+1"]) {
  a[k] = 3;
}
console.log(seen.join(), a[1], Object.keys(a).join());
