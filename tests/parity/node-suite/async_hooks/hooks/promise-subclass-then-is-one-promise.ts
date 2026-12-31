import { createHook } from "node:async_hooks";
// `then` of a Promise subclass instance makes one promise, as `then` of a
// plain promise does: the instance it returns.
class Sub extends Promise<number> {}
class Own extends Promise<number> {
  constructor(executor: any) {
    super(executor);
  }
}
let made = 0;
const hook = createHook({
  init(_id, type) {
    if (type === "PROMISE") made++;
  },
});
const count = (make: () => unknown) => {
  made = 0;
  hook.enable();
  make();
  hook.disable();
  return made;
};
const plain = Promise.resolve(1);
const sub = Sub.resolve(1);
const deep = sub.then((v) => v);
console.log("plain", count(() => plain.then((v) => v)));
console.log("then", count(() => sub.then((v) => v)));
console.log("then of a derived instance", count(() => deep.then((v) => v)));
console.log("resolve", count(() => Sub.resolve(1)), count(() => Own.resolve(1)));
console.log("reject", count(() => Sub.reject(1).then(() => 0, () => 0)));
console.log("new", count(() => new Sub((r) => r(1))), count(() => new Own((r: any) => r(1))));
