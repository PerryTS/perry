// `require` of a JSON file as part of an expression, in a program that needs no loader at run time.
import whole from "./fixtures/json-expression/whole.cjs";
import member from "./fixtures/json-expression/member.cjs";
import pattern from "./fixtures/json-expression/pattern.cjs";
import array from "./fixtures/json-expression/bare.cjs";
console.log(JSON.stringify(whole), JSON.stringify(array), JSON.stringify(pattern));
console.log((member as any).version, (member as any).again() === whole);
import deferred from "./fixtures/json-expression/deferred.cjs";
console.log((deferred as any).read().join());
