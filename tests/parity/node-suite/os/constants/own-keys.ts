import os from "node:os";
import * as osNs from "node:os";

// os.constants and its tables are ordinary null-prototype objects whose own
// keys are their constants, in Node's order.
const oc = os.constants;
console.log("os.constants keys:", Object.keys(oc).join(","));
console.log("namespace import agrees:", Object.keys(osNs.constants).join(",") === Object.keys(oc).join(","));
console.log("hasOwn signals:", Object.hasOwn(oc, "signals"), "signals" in oc);
console.log("signals descriptor:", JSON.stringify(Object.getOwnPropertyDescriptor(oc, "signals"), (k, v) => (k === "value" ? typeof v : v)));
console.log("UV_UDP_REUSEADDR descriptor:", JSON.stringify(Object.getOwnPropertyDescriptor(oc, "UV_UDP_REUSEADDR")));
console.log("os.constants prototype is null:", Object.getPrototypeOf(oc) === null);

const tables: [string, Record<string, number>, string][] = [
  ["signals", oc.signals as Record<string, number>, "SIGINT"],
  ["errno", oc.errno as Record<string, number>, "ENOENT"],
  ["priority", oc.priority as Record<string, number>, "PRIORITY_LOW"],
  ["dlopen", oc.dlopen as Record<string, number>, "RTLD_LAZY"],
];
for (const [name, t, probe] of tables) {
  const keys = Object.keys(t);
  const fi: string[] = [];
  for (const k in t) fi.push(k);
  console.log(name, "keys:", keys.join(","));
  console.log(
    name,
    "agree:",
    Object.getOwnPropertyNames(t).join(",") === keys.join(","),
    fi.join(",") === keys.join(","),
    Object.keys({ ...t }).join(",") === keys.join(","),
    keys.every((k) => typeof t[k] === "number"),
  );
  console.log(name, "probe:", Object.hasOwn(t, probe), probe in t, "toString" in t, Object.getPrototypeOf(t) === null);
  console.log(name, "descriptor:", JSON.stringify(Object.getOwnPropertyDescriptor(t, probe)) === JSON.stringify({ value: t[probe], writable: false, enumerable: true, configurable: false }));
  console.log(name, "JSON:", JSON.stringify(t));
  console.log(name, "no internal key:", !keys.includes("__module__"));
}
console.log("JSON round trip:", JSON.stringify(JSON.parse(JSON.stringify(oc))) === JSON.stringify(oc));
console.log("JSON nested keys:", Object.keys(JSON.parse(JSON.stringify(oc))).join(","));
