// #10821 row 3 -- object identity and surface for `perry/tui` handles.
import { Text, state, useApp } from "perry/tui";
const a: any = Text("alpha");
const b: any = Text("beta");
const app: any = useApp();
const s = state(0);
s.set(7);
const m = new Map<any, string>([[a, "one"], [b, "two"]]);
let sink: any[] = [];
for (let i = 0; i < 200000; i++) { sink.push({ i: i, j: i + 1 }); }
sink = [];
console.log("state", s.get());
console.log("map", m.get(a), m.get(b), m.size);
console.log("identity", a === a, a === b, useApp() === app);
console.log("surface", typeof a, JSON.stringify(a));
