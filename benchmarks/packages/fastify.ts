// sizes: 200 2000
// operation: one request injected
import Fastify from "fastify";
const N = Number(process.argv[2] ?? 1);
const app = Fastify();
app.post<{ Params: { id: string }; Body: { name: string; price: number } }>("/items/:id", async (req) => ({ id: Number(req.params.id), ...req.body }));
let sum = 0;
for (let r = 0; r < N; r++) {
  const res = await app.inject({ method: "POST", url: "/items/" + r, payload: { name: "item", price: r } });
  sum += res.statusCode + (res.json() as { id: number }).id;
}
console.log(sum);
