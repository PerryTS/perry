// R-SCOPE-PARAM: async functions and generators keep their parameters' own
// cells; a plain function called from them joins the group. Same output.
function churn(n: number) { let k: unknown[] = []; for (let i = 0; i < n; i++) k = [k.length, { i }]; return k.length; }
async function work(job: { id: number; left: number }, tag: { s: string }) {
  let done = 0;
  const tick = async () => { done++; job = { id: job.id, left: job.left - 1 }; tag = { s: tag.s + "." }; await null; };
  while (job.left > 0) { await tick(); churn(500); }
  return job.id + ":" + done + ":" + tag.s;
}
function* walk(list: { v: number }[], from: { i: number }) {
  let yielded = 0;
  const advance = () => { from = { i: from.i + 1 }; yielded++; };
  while (from.i < list.length) { yield list[from.i].v + yielded * 100; advance(); churn(300); }
  return yielded;
}
async function* both(seed: { n: number }) {
  let k = 0;
  const up = () => { seed = { n: seed.n * 2 }; k++; };
  for (let i = 0; i < 4; i++) { up(); await null; yield seed.n + k; }
}
function plain(cfg: { base: number }) {
  let n = 0;
  return async (add: { by: number }) => { n++; cfg = { base: cfg.base + add.by }; await null; return cfg.base + n; };
}
async function main() {
  console.log(await Promise.all([work({ id: 1, left: 3 }, { s: "a" }), work({ id: 2, left: 5 }, { s: "b" })]));
  console.log([...walk([{ v: 1 }, { v: 2 }, { v: 3 }, { v: 4 }], { i: 1 })]);
  const out: number[] = [];
  for await (const v of both({ n: 3 })) out.push(v);
  console.log(out);
  const p = plain({ base: 10 });
  console.log(await p({ by: 1 }), await p({ by: 5 }), await p({ by: -3 }));
}
main();
