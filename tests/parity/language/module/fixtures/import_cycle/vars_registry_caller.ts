import { mark, register } from "./vars_registry.ts";

register("one");
register("two");
mark("early");
let kept: any[] = [];
for (let i = 0; i < 100000; i++) {
  kept.push({ i, s: "k" + i });
  if (kept.length > 500) kept = [];
}
