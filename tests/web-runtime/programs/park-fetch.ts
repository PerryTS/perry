const start = Date.now();
setTimeout(() => console.log("timer"), 10000);
const response = await fetch(process.argv[2]);
console.log(response.status, Date.now() - start < 500);
process.exit(0);
