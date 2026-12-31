// refresh() of a timer in its own callback and in the microtasks of it: a
// one-shot runs again, an interval keeps its period, a cleared timer stays over.
import { AsyncLocalStorage } from "node:async_hooks";

type Say = (text: string) => void;
const parts: [string, string[]][] = [];
function part(name: string, run: (say: Say) => void) {
  const said: string[] = [];
  parts.push([name, said]);
  run((text) => said.push(text));
}

part("in the callback", (say) => {
  let n = 0;
  const t = setTimeout((arg: string) => {
    say(arg + ++n);
    if (n < 3) t.refresh();
    say(String(t.hasRef()));
  }, 2, "run");
});
part("on this, twice", (say) => {
  let n = 0;
  const t: any = setTimeout(function (this: any) {
    say(String(this === t) + ++n);
    if (n < 3) this.refresh().refresh();
  }, 2);
});
part("in a microtask", (say) => {
  let n = 0;
  const t = setTimeout(() => {
    say("run" + ++n);
    if (n === 1) queueMicrotask(() => t.refresh());
    if (n === 2) process.nextTick(() => t.refresh());
    if (n === 3) Promise.resolve().then(() => t.refresh());
  }, 2);
});
part("not in the same phase", (say) => {
  let n = 0;
  const t = setTimeout(() => {
    say("run" + ++n);
    if (n === 2) return;
    t.refresh();
    const end = performance.now() + 10;
    while (performance.now() < end) {}
    setImmediate(() => say("immediate"));
  }, 2);
});
part("a callback that throws", (say) => {
  let n = 0;
  process.on("uncaughtException", (error) => say(error.message));
  const t = setTimeout(() => {
    if (++n < 3) t.refresh();
    throw new Error("thrown" + n);
  }, 2);
});

part("cleared before it ran", (say) => {
  const t = setTimeout(() => say("run"), 2);
  clearTimeout(t);
  say(String(t.refresh() === t));
});
part("cleared, then refreshed", (say) => {
  const t = setTimeout(() => {
    say("run");
    clearTimeout(t);
    t.refresh();
  }, 2);
});
part("refreshed, then cleared", (say) => {
  const t = setTimeout(() => {
    say("run");
    t.refresh();
    clearTimeout(t);
  }, 2);
});
part("refreshed, then cleared in a microtask", (say) => {
  const t = setTimeout(() => {
    say("run");
    t.refresh();
    queueMicrotask(() => clearTimeout(t));
  }, 2);
});
part("cleared, then refreshed in a microtask", (say) => {
  const t = setTimeout(() => {
    say("run");
    queueMicrotask(() => {
      clearTimeout(t);
      t.refresh();
    });
  }, 2);
});

part("an interval", (say) => {
  let n = 0;
  const t = setInterval(() => {
    say("run" + ++n);
    t.refresh();
    if (n === 3) clearInterval(t);
  }, 2);
});
part("an interval in a microtask", (say) => {
  let n = 0;
  const t = setInterval(() => {
    say("run" + ++n);
    queueMicrotask(() => {
      t.refresh();
      if (n === 3) clearInterval(t);
    });
  }, 2);
});
part("an interval cleared first", (say) => {
  const t = setInterval(() => {
    say("run");
    clearInterval(t);
    t.refresh();
  }, 2);
});

part("unref before and in the callback", (say) => {
  let n = 0;
  const t = setTimeout(() => {
    say(String(t.hasRef()));
    if (++n === 1) t.refresh();
    if (n === 2) t.refresh().ref();
    if (n === 3) t.refresh().unref();
  }, 2);
  t.unref();
});

// A refresh in the callback keeps the store of the setTimeout call. After the
// callback the timer begins anew, with the store of the refresh.
const store = new AsyncLocalStorage<string>();
part("its AsyncLocalStorage store", (say) => {
  let n = 0;
  const t = store.run("first", () => setTimeout(() => {
    say(String(store.getStore()));
    n++;
    if (n === 1) store.run("callback", () => t.refresh());
    if (n === 2) queueMicrotask(() => store.run("microtask", () => t.refresh()));
  }, 2));
});

setTimeout(() => {
  for (const [name, said] of parts) console.log(name + ":", said.join(" "));
  // Nothing else keeps the process alive from here.
  let n = 0;
  const last = setTimeout(() => {
    console.log("alive", ++n);
    if (n === 1) last.refresh();
    if (n === 2) queueMicrotask(() => last.refresh());
  }, 2);
}, 200);
