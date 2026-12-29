// Subscribers, stores and traced functions that allocate enough to collect: the
// ones after them get the same message, context, `this` and arguments.
import dc from "node:diagnostics_channel";
import { AsyncLocalStorage } from "node:async_hooks";

const work = () => {
  const made: any[] = [];
  for (let i = 0; i < 40000; i++) made.push({ i, text: "x" + i });
  return made.length;
};

const channel = dc.channel("collecting");
const got: any[] = [];
for (let i = 0; i < 4; i++) {
  channel.subscribe((message: any, name) => {
    work();
    got.push([i, message.id, name]);
  });
}
channel.publish({ id: 7 });
console.log(got);

const bound = dc.channel("bound");
const stores = [1, 2, 3].map(() => new AsyncLocalStorage<any>());
for (const [i, store] of stores.entries()) {
  bound.bindStore(store, (data: any) => {
    work();
    return { id: data.id + i };
  });
}
const receiver = { name: "receiver" };
const ran = bound.runStores(
  { id: 10 },
  function (this: any, a: any, b: any) {
    work();
    return [this.name, a.a, b.b, stores.map((store) => store.getStore().id)];
  },
  receiver,
  { a: 1 },
  { b: 2 },
);
console.log(ran);

const traced = dc.tracingChannel("traced");
const events: any[] = [];
const note = (event: string) => (message: any) => {
  work();
  events.push([event, message.id, message.result?.value, message.error?.message]);
};
traced.subscribe({
  start: note("start"),
  end: note("end"),
  asyncStart: note("asyncStart"),
  asyncEnd: note("asyncEnd"),
  error: note("error"),
} as any);

function traceable(this: any, argument: any) {
  work();
  return { value: this.name + argument.a };
}
console.log(traced.traceSync(traceable, { id: 1 } as any, receiver, { a: 1 }));
try {
  traced.traceSync(
    () => {
      work();
      throw new Error("thrown");
    },
    { id: 2 } as any,
  );
} catch (error: any) {
  console.log(error.message);
}
traced.traceCallback(
  function (this: any, argument: any, done: any) {
    work();
    done(null, { value: this.name + argument.a });
  },
  -1,
  { id: 3 } as any,
  receiver,
  { a: 3 },
  (_error: any, result: any) => {
    work();
    console.log(result);
  },
);
console.log(events);
