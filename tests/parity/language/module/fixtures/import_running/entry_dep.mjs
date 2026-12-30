const entry = import("../../import-while-running.ts");
export async function fromEntryDependency() {
  const m = await entry;
  return ["entry from dependency", m.label, m.default, m.Thing.made].join();
}
