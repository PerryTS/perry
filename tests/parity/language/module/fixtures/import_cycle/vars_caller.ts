import { bump, read, shared, store } from "./vars.ts";

export const seen: string[] = [];
export function churn() {
  let kept: any[] = [];
  for (let i = 0; i < 100000; i++) {
    kept.push({ i, s: "k" + i });
    if (kept.length > 500) kept = [];
  }
}
console.log("before", read(), shared);
store("early");
bump();
churn();
store("kept");
bump();
churn();
console.log("after", read(), JSON.stringify(shared));
export function peek() { return JSON.stringify(shared); }
