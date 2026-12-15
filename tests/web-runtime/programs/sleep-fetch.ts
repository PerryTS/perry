const answered = fetch(process.argv[2]);
const start = Date.now();
Bun.sleepSync(400);
console.log(Date.now() - start >= 400);
console.log((await answered).status);
