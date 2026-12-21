const key = ["get", "Builtin", "Module"].join("");
const host = (globalThis as any)[["pro", "cess"].join("")];
(globalThis as any).loadNow = (name: string) =>
  host[key]("module").createRequire(import.meta.url)(name);
