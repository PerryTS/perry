// sizes: 200 2000
// operation: one object accepted and one refused
import { z } from "zod";
const N = Number(process.argv[2] ?? 1);
const user = z.object({
  id: z.number().int(), name: z.string().min(1), email: z.string().email(),
  tags: z.array(z.string()), address: z.object({ city: z.string(), zip: z.string().optional() }),
});
let sum = 0;
for (let r = 0; r < N; r++) {
  sum += user.parse({ id: r, name: "user " + r, email: "a@example.com", tags: ["x", "y"], address: { city: "Barcelona" } }).id;
  if (!user.safeParse({ id: "no", name: "" }).success) sum++;
}
console.log(sum);
