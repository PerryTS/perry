// The calls of a promise's built-in methods before anything has read
// Promise.prototype, and the same calls after it was read and extended.
const pick = (x: any): any => x;
const log: string[] = [];
const calls = (round: string) => {
  const ok = pick(Promise.resolve(1));
  const no = pick(Promise.reject(new Error("no")));
  const none: any[] = [];
  const name = pick("then");
  ok.then((v: number) => log.push(`${round} then ${v}`));
  ok.then();
  ok.then(1, "x").then((v: number) => log.push(`${round} not callable ${v}`));
  no.catch((e: Error) => log.push(`${round} catch ${e.message}`));
  no.then(null, (e: Error) => log.push(`${round} rejected ${e.message}`));
  no.finally(() => log.push(`${round} finally`)).catch(() => 0);
  ok[name]((v: number) => log.push(`${round} computed ${v}`));
  ok.then(...none, (v: number) => log.push(`${round} spread ${v}`));
  return ok.finally(() => 2).then((v: number) => log.push(`${round} kept ${v}`));
};
await calls("before");
console.log(log.splice(0).join("\n"));

// The same call many times: which way it is answered must not show.
const many = async (count: number) => {
  const p = pick(Promise.resolve(1));
  const seen = { called: 0, distinct: 0, sum: 0 };
  let last: any = p;
  const all: any[] = [];
  for (let i = 0; i < count; i++) {
    const next = p.then((v: number) => (seen.called++, v + i));
    if (next !== last && next !== p) seen.distinct++;
    last = next;
    all.push(next);
  }
  for (const v of await Promise.all(all)) seen.sum += v;
  return JSON.stringify(seen);
};
console.log(await many(1100));

const proto = Promise.prototype as any;
console.log(typeof proto.then, pick(Promise.resolve(1)).then() instanceof Promise);
await calls("after");
console.log(log.splice(0).join("\n"));

Object.defineProperty(proto, "extra", { value: () => "extra", configurable: true });
console.log(pick(Promise.resolve(1)).extra());
await calls("extended");
console.log(log.join("\n"));
