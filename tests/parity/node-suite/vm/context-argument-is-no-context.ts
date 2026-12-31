// The context argument is a JS value: a Number is refused by its type, also a
// subnormal one.
import vm from "node:vm";
for (const text of ['"abcde"', "5", "1.1", "-2.5e-310", "2.5e-310", "{}", "[1]"]) {
  try {
    vm.runInContext("1", JSON.parse(text));
    console.log(text, "ran");
  } catch (e: any) {
    console.log(text, e.name, e.code);
  }
}
