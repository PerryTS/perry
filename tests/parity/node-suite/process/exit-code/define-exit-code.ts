// process.exitCode is a fixed accessor: no definition changes the exit status.
const object: any = process;
object.exitCode = 3;
const define = (descriptor: any) => {
  let thrown = "defined";
  try { Object.defineProperty(object, "exitCode", descriptor); } catch (error: any) { thrown = `${error.name}: ${error.message}`; }
  console.log(JSON.stringify(descriptor), thrown, Reflect.defineProperty(object, "exitCode", descriptor), object.exitCode);
};
define({ enumerable: false });
define({ configurable: true });
define({ writable: true });
define({ value: 5 });
define({ value: 3 });
define({ writable: false });
define({ get: () => 5 });
define({ enumerable: true });
define({});
object.exitCode = 4;
console.log(object.exitCode);
process.on("exit", (code) => { console.log("exit", code); object.exitCode = 0; });
