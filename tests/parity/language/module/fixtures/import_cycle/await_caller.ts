import { make } from "./await_factory.ts";
for (let i = 0; i < 3; i++) { const t: any = make(i); console.log("b", JSON.stringify(t), t.up(), t.g); }
await null;
for (let i = 0; i < 3; i++) { const t: any = make(i); console.log("b2", JSON.stringify(t), t.up(), t.g); }
