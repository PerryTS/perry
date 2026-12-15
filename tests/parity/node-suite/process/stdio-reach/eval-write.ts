// K-B1: dynamic code can reach process.stdout as a value.
const src = "process.stdout.write('from eval\\n'); typeof process.stdout";
console.log(eval(src));
