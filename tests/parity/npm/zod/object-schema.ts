import { z } from "zod";
import { z as z3 } from "zod/v3";

const v4 = z.object({ a: z.number(), b: z.array(z.string()), c: z.union([z.literal(1), z.null()]) });
console.log(v4.parse({ a: 1, b: ["x"], c: null }));
console.log(JSON.stringify(v4.safeParse({ a: "1", b: [2] }).error?.issues));

const v3 = z3.object({ a: z3.number().min(2), b: z3.string().optional() });
console.log(v3.parse({ a: 3 }));
console.log(JSON.stringify(v3.safeParse({ a: 1 }).error?.issues));
