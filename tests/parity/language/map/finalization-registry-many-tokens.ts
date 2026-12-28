// unregister on a large registry: shared tokens, tokens registered again,
// array tokens that grow, and tokens that were never registered.
const registry = new FinalizationRegistry(() => {});
const targets: object[] = [];
const shared: object[] = [{ a: 1 }, [], () => {}, Symbol("token") as any];
const own: object[] = [];
const register = (i: number) => {
  const target = { i };
  targets.push(target);
  if (i % 3 === 0) registry.register(target, i, shared[(i / 3) % shared.length]);
  else if (i % 3 === 1) registry.register(target, i, target), own.push(target);
  else registry.register(target, i);
};
const all = (tokens: object[]) => tokens.map((token) => Number(registry.unregister(token))).join("");

for (let i = 0; i < 200; i++) register(i);
console.log(registry.unregister({}), registry.unregister(shared[0]), registry.unregister(shared[0]));
for (let i = 200; i < 400; i++) register(i);
for (let i = 0; i < 500; i++) (shared[1] as number[]).push(i);

let garbage: any[] = [];
for (let i = 0; i < 50_000; i++) garbage.push({ i });
garbage = [];

console.log(all(shared), all(shared));
console.log(all(own.slice(0, 100)), all(own));
for (let i = 400; i < 700; i++) register(i);
console.log(all(shared), all(own.slice(-50)), registry.unregister(targets[2]));
console.log(targets.length);
