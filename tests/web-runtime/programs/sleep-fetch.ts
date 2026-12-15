const answered = fetch(process.argv[2]);
const start = Date.now();
Bun.sleepSync(400);
console.log(Date.now() - start >= 390);
console.log((await answered).status);
