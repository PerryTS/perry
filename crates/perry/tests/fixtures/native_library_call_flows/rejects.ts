import { pre } from "natx";

// `rejects: "error"`: the rejection is an Error made from a message.
async function main() {
  console.log("ok", (await pre(3)) + 1);
  try {
    await pre(-1);
    console.log("no throw");
  } catch (e: any) {
    console.log(e instanceof Error, e.name, e.message, e.code, typeof e.stack);
    console.log(Object.getPrototypeOf(e) === Error.prototype);
  }
  await pre(-1).then(
    () => console.log("fulfilled"),
    (e: any) => console.log("rejected", e.message.length),
  );
}
main();
