import { prelie } from "natx";

// The library declares `rejects: "error"` and rejects with the number.
async function main() {
  try {
    await prelie(2);
    console.log("no throw");
  } catch (e: any) {
    console.log(typeof e, e instanceof TypeError, e.name, e.constructor === TypeError);
    console.log(Object.getPrototypeOf(e) === Error.prototype, Object.getPrototypeOf(e) === TypeError.prototype);
    console.log(e.message.includes("js_natx_prelie"), e.message.includes('"rejects": "error"'));
  }
  await prelie(3).catch((e: any) => console.log("catch", e instanceof TypeError, e.message.length > 20));
}
main();
