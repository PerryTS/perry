// Loops the runtime runs itself, without compiled code in them, still collect:
// interpreted code makes 6 GB of strings. The loops over a built-in callback
// make as much in runtime-loops-collect-{sort,foreach,every,map,iterator}.ts.
const MB = 1 << 20;
const body = ["let total = 0;", "for (let i = 0; i < n; i++)", "total += ('x'.repeat(size) + i).length;", "return total;"];
console.log(new Function("n", "size", body.join(" "))(6144, MB) / MB);
