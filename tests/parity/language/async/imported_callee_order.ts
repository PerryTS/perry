// The callee and the receiver that an import names are read before an argument that suspends.
import value, { changeDefault, fn, resetDefault } from "./fixtures/live-default.ts";
import * as live from "./fixtures/live-bindings.ts";
import { box, call, change, count, Made, maybe, renamed, reset, tag } from "./fixtures/live-bindings.ts";
import * as all from "./fixtures/live-reexports.ts";
import again, { again as called, box as boxed } from "./fixtures/live-reexports.ts";

const later = async () => (changeDefault(), change());
const more = async () => ["a", "b"];
const show = (name: string, result: unknown) => {
  console.log(name, JSON.stringify(result));
  reset();
  resetDefault();
};
const attempt = async (name: string, run: () => Promise<unknown>) => {
  try {
    show(name, await run());
  } catch (error: any) {
    show(name, error.name);
  }
};

await attempt("namespace call", async () => live.call(await later()));
await attempt("namespace receiver", async () => live.box.m(await later()));
await attempt("namespace computed", async () => live["call"](await later()));
await attempt("namespace new", async () => new live.Made(await later()));
await attempt("namespace static", async () => live.Made.make(await later()));
await attempt("namespace tag", async () => live.tag`${await later()}`);
await attempt("namespace value", async () => [live.count, await later(), live.count]);
await attempt("namespace sum", async () => live.count + ((await later()) && live.count));
await attempt("namespace renamed", async () => live.renamed.m(await later()));
await attempt("namespace optional", async () => live.maybe?.(await later()));
await attempt("namespace optional receiver", async () => live.box?.m(await later()));
await attempt("namespace optional method", async () => live.box.m?.(await later()));
await attempt("namespace null", async () => live.maybe(await later()));
await attempt("default receiver", async () => value.m(await later()));
await attempt("default optional", async () => value?.m(await later()));
await attempt("beside the default", async () => fn(await later()));
await attempt("named call", async () => call(await later()));
await attempt("named receiver", async () => box.m(await later()));
await attempt("named new", async () => new Made(await later()));
await attempt("named static", async () => Made.make(await later()));
await attempt("named tag", async () => tag`${await later()}`);
await attempt("named renamed", async () => renamed.m(await later()));
await attempt("named optional", async () => maybe?.(await later()));
await attempt("named value", async () => [count, await later(), count]);
await attempt("re-exported namespace", async () => all.call(await later()));
await attempt("re-exported renamed", async () => all.again(await later()));
await attempt("re-exported receiver", async () => all.box.m(await later()));
await attempt("re-exported named", async () => called(await later()));
await attempt("re-exported named receiver", async () => boxed.m(await later()));
await attempt("re-exported default", async () => again.m(await later()));
await attempt("spread", async () => live.call(await later(), ...(await more())));
await attempt("spread first", async () => live.call(...(await more()), await later()));
await attempt("spread receiver", async () => box.m(...[await later()]));
await attempt("spread named", async () => call(...[await later()]));
await attempt("spread new", async () => new live.Made(...[await later()]));
await attempt("nested", async () => live.call(live.call(await later())));
await attempt("nested awaits", async () => live.call(await live.call(await later())));
await attempt("second argument", async () => live.call(live.count, await later(), live.count));
await attempt("in a condition", async () => live.call(live.count > 1 ? 0 : await later()));

function* steps(): any {
  show("yield namespace call", live.call(yield));
  show("yield namespace receiver", live.box.m(yield));
  show("yield default", value.m(yield));
  show("yield named", call(yield));
  show("yield new", new live.Made(yield));
  show("yield spread", live.call(...(yield)));
}
const it = steps();
it.next();
while (!it.next((changeDefault(), change())).done);

async function* emit() {
  yield live.call(await later());
}
for await (const result of emit()) show("async generator", result);
class Holder {
  async run() {
    return live.box.m(await later());
  }
  field = async () => value.m(await later());
}
await attempt("method", () => new Holder().run());
await attempt("field", () => new Holder().field());
