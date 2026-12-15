const start = Date.now();
setTimeout(() => console.log("timer"), 10000);
const response = await fetch("data.json");
console.log(response.status, Date.now() - start < 500);
process.exit(0);
