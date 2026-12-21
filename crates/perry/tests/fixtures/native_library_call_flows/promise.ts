import { ps, pn, prej, pjson } from "natx";

// ABI 0.6 `promise<T>`: what each promise is fulfilled with is the declared
// kind, checked at its settlement under verify-facts.
ps(3).then((s: string) => console.log("ps", s, typeof s, s.length));
pn(4).then((n: number) => console.log("pn", n + 1, typeof n));
// The ABI declares no rejection kind: a rejection is a native-born value.
prej(5).then(
  () => console.log("prej fulfilled"),
  (e: any) => console.log("prej", e, typeof e),
);
pjson(1).then((r: any) => console.log("pjson", r.flag, r.n, Object.keys(r).join()));
async function main() {
  const s = await ps(7);
  console.log("await", s, s.length);
  try {
    await prej(6);
  } catch (e: any) {
    console.log("caught", e);
  }
  console.log("json", JSON.stringify(await pjson(2)));
}
main();
console.log("sync");
