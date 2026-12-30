// sizes: 8000 80000
// operation: one line written with console.log to a pipe
const N = Number(process.argv[2] ?? 1);
for (let i = 0; i < N; i++) console.log("request", i, "done", true);
