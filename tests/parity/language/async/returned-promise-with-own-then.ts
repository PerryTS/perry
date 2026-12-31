// The promise that an async function returns is resolved with the returned
// value, so the own `then` of a returned native promise is read and called.
const withGetter = (get: () => any) => Object.defineProperty(Promise.resolve(1), "then", { get });
const throwing = () => withGetter(() => { throw "getter threw"; });
const own = () => withGetter(() => (resolve: any) => resolve("own"));
const rejecting = () => withGetter(() => (_: any, reject: any) => reject("own rejected"));
const notCallable = () => withGetter(() => 5);
const plain = () => Promise.resolve("plain");

async function run() {
  for (const make of [throwing, own, rejecting, notCallable, plain]) {
    const direct = async () => make();
    const after = async () => { await 0; return make(); };
    const caught = async () => { try { await 0; return make(); } finally { await 0; } };
    for (const f of [direct, after, caught]) {
      await f().then(
        (v: any) => console.log(make.name, f.name, "ok", v instanceof Promise ? "promise" : v),
        (e: any) => console.log(make.name, f.name, "rejected", e),
      );
    }
  }
}
run().then(() => {
  const log: string[] = [];
  const tick = (n: number): any => n && Promise.resolve().then(() => (log.push("t" + n), tick(n - 1)));
  tick(6);
  (async () => own())().then((v: any) => log.push(v));
  (async () => { await 0; return own(); })().then((v: any) => log.push("after " + v));
  (async () => plain())().then((v: any) => log.push(v));
  setTimeout(() => console.log(log.join()), 5);
});
