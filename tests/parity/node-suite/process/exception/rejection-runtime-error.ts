// The listener stores a string into a field that held a number. The error comes
// from the runtime, not from a `throw` of the program.
class Holder {
  x: any = 1;
}
const holder = new Holder();
process.on("unhandledRejection", (error: any) => {
  holder.x = "s" + error.name;
  setTimeout(() => console.log(holder.x + 1), 1);
});
async function read() {
  const o: any = process.argv.length > 100 ? {} : undefined;
  return o.x;
}
read();
