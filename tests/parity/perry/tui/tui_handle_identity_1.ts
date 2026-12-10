// #10821 row 3 -- object identity and surface for `perry/tui` handles.
import { Text, state, useApp, useStdout, useFocusManager } from "perry/tui";
const a: any = Text("alpha");
const b: any = Text("beta");
const app: any = useApp();
const so: any = useStdout();
const fm: any = useFocusManager();
const s: any = state(0);
console.log("typeof", typeof a, typeof app, typeof s);
console.log("collide", app === a, app === so, so === fm, s === a);
console.log("stable", useApp() === app, useStdout() === so, a === a);
console.log("distinct", a === b);
const set = new Set<any>([a, b, app, so, fm, s]);
console.log("setsize", set.size);
const m = new Map<any, string>([[a, "one"], [b, "two"]]);
console.log("map", m.size, m.get(a), m.get(b));
console.log("surface", JSON.stringify(a), JSON.stringify(s), JSON.stringify(app));
console.log("keys", JSON.stringify(Object.keys(a)), JSON.stringify(Object.getOwnPropertyNames(a)));
