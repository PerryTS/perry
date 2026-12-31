// parity-node-argv: --js-defer-import-eval
// A module that defers a target whose top-level await has already failed is
// rejected with the same error, as the first one was.
const caught: unknown[] = [];
const note = (label: string) => (e: unknown) => {
  caught.push(e);
  console.log(label, (e as Error).message, e === caught[0]);
};
await import("./fixtures/import_defer/defers_rejects_first.ts").catch(note("first"));
await import("./fixtures/import_defer/defers_rejects_second.ts").catch(note("second"));
await import("./fixtures/import_defer/uses_rejects.ts").catch(note("target"));
console.log(caught.length);
