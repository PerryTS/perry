// sizes: 200 1200
// operation: one token signed and verified
import jwt from "jsonwebtoken";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const token = jwt.sign({ sub: "user-" + r, n: r }, "a secret of the benchmark", { algorithm: "HS256", noTimestamp: true });
  sum += token.length + (jwt.verify(token, "a secret of the benchmark", { algorithms: ["HS256"] }) as { n: number }).n;
}
console.log(sum);
