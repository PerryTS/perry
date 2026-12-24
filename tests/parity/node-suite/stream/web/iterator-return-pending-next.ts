// return() of a stream's async iterator waits for the next() already under way:
// that read still gets its chunk, and only then is the source let go.
const show = (name: string, p: Promise<any>) =>
  p.then(
    (r) => console.log(name, r.done, r.value),
    (e) => console.log(name, "rejected", e.name),
  );
const wait = () => new Promise((r) => setTimeout(r, 5));

for (const preventCancel of [false, true]) {
  console.log("preventCancel", preventCancel);
  let c: any;
  const s: any = new ReadableStream({
    start(k) { c = k; },
    cancel() { console.log("cancel"); },
  });
  const it = s.values({ preventCancel });
  const all = [
    show("next 1", it.next()),
    show("next 2", it.next()),
    show("return", it.return()),
    show("next after return", it.next()),
    show("second return", it.return()),
  ];
  await wait();
  console.log("locked", s.locked);
  c.enqueue("a");
  await wait();
  console.log("locked", s.locked);
  c.enqueue("b");
  if (preventCancel) c.enqueue("c");
  await Promise.all(all);
  console.log("locked", s.locked);
  if (preventCancel) console.log("left", (await s.getReader().read()).value);
}

for (const end of ["close", "error"]) {
  let c: any;
  const s: any = new ReadableStream({ start(k) { c = k; } });
  const it = s.values();
  const all = [show(end + " next", it.next()), show(end + " return", it.return())];
  if (end === "close") c.close();
  else c.error(new RangeError("x"));
  await Promise.all(all);
  console.log("locked", s.locked);
}

// One next() and nothing behind the return(): the source may still enqueue.
for (const preventCancel of [false, true]) {
  let c: any;
  const s: any = new ReadableStream({ start(k) { c = k; } });
  const it = s.values({ preventCancel });
  const next = show("only next", it.next());
  const returned = it.return();
  await wait();
  try {
    c.enqueue("late");
  } catch (e: any) {
    console.log("enqueue threw", e.name);
  }
  await next;
  await returned;
  console.log("locked", s.locked);
}
