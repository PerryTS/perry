async function* source() { yield 1; }
const proto = Object.getPrototypeOf(Object.getPrototypeOf(source.prototype));
const dispose = proto[Symbol.asyncDispose];
console.log(dispose.name, dispose.length);
async function test(receiver: any) {
  try {
    console.log("resolved", await dispose.call(receiver));
  } catch (e: any) {
    console.log("rejected", e.name);
  }
}
async function run() {
  const iterator = source();
  await test(iterator);
  console.log("closed", (await iterator.next()).done);
  const target = {
    return(...args: any[]) {
      console.log("return", this === target, args.length, args[0]);
      return Promise.resolve(7);
    },
  };
  await test(target);
  await test({});
  await test({ return: null });
  await test({ return: 1 });
  await test({ get return() { throw new RangeError(); } });
  await test({ return() { return Promise.reject(new Error()); } });
}
run();
