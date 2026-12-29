// The class of an object is known when only the function that makes it is imported.
import { createECDH, createSign } from "node:crypto";

const describe = (value: any) => {
  const parents: string[] = [];
  for (let p = Object.getPrototypeOf(value); p; p = Object.getPrototypeOf(p)) parents.push(p.constructor.name);
  return `${value.constructor.name}: ${parents.join(" > ")}`;
};
console.log(describe(createSign("sha256")));
console.log(describe(createECDH("prime256v1")));
