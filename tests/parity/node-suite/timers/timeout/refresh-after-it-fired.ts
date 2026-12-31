// refresh() of a setTimeout timer in a later turn, after its callback is over:
// it runs again with its arguments, unless something cleared it.
import { AsyncLocalStorage } from "node:async_hooks";

type Say = (text: string) => void;
const parts: [string, string[]][] = [];
function part(name: string, run: (say: Say) => void) {
  const said: string[] = [];
  parts.push([name, said]);
  run((text) => said.push(text));
}
// Each timer of a part fires at 2 ms; this runs long after.
const later = (run: () => void) => setTimeout(run, 40);

part("with this and its arguments, three times", (say) => {
  let n = 0;
  const t: any = setTimeout(function (this: any, a: string, b: { v: number }) {
    say(a + b.v + ++n + (this === t));
    if (n < 4) later(() => say(String(t.refresh() === t)));
  }, 2, "x", { v: 7 });
});
part("two refreshes, one run", (say) => {
  let n = 0;
  const t = setTimeout(() => say("run" + ++n), 2);
  later(() => t.refresh().refresh());
});
const clears: [string, (t: any) => void][] = [
  ["clearTimeout", (t) => clearTimeout(t)],
  ["clearInterval", (t) => clearInterval(t)],
  ["close", (t) => t.close()],
  ["dispose", (t) => t[Symbol.dispose]()],
  ["clearImmediate, which is not for it", (t) => clearImmediate(t)],
];
for (const [name, clear] of clears) {
  part(name, (say) => {
    const t = setTimeout(() => say("run"), 2);
    later(() => {
      clear(t);
      t.refresh();
    });
  });
}
part("refreshed, then cleared for good", (say) => {
  const t = setTimeout(() => say("run"), 2);
  later(() => {
    t.refresh();
    clearTimeout(t);
    later(() => t.refresh());
  });
});
part("an interval that was cleared", (say) => {
  const t = setInterval(() => {
    say("run");
    clearInterval(t);
  }, 2);
  later(() => t.refresh());
});
part("unref before it fired", (say) => {
  const t = setTimeout(() => say("run " + t.hasRef()), 2).unref();
  later(() => say(String(t.refresh().hasRef())));
});
part("unref after it fired", (say) => {
  const t = setTimeout(() => say("run " + t.hasRef()), 2);
  later(() => say(String(t.unref().refresh().hasRef())));
});
part("ref after it fired", (say) => {
  const t = setTimeout(() => say("run " + t.hasRef()), 2).unref();
  later(() => say(String(t.ref().refresh().hasRef())));
});
part("a callback that throws", (say) => {
  let n = 0;
  process.on("uncaughtException", (error) => say(error.message));
  const t = setTimeout(() => {
    throw new Error("thrown" + ++n);
  }, 2);
  later(() => t.refresh());
});
const store = new AsyncLocalStorage<string>();
part("the AsyncLocalStorage store of the refresh", (say) => {
  const t = store.run("first", () => setTimeout(() => say(String(store.getStore())), 2));
  later(() => store.run("later", () => t.refresh()));
});

setTimeout(() => {
  for (const [name, said] of parts) console.log(name + ":", said.join(" "));
  // Last, only the refreshed timer keeps the process alive.
  const alive = setTimeout(() => console.log("alive"), 2);
  later(() => alive.refresh());
}, 400);
