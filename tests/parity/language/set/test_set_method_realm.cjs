const vm = require("node:vm");
const foreign = vm.runInNewContext("({ Set, receiver: new Set([1, 2]) })");
const local = new Set([2, 3]);
for (const name of ["union", "intersection", "difference", "symmetricDifference"]) {
  for (const [label, methodRealm, receiverRealm, receiver] of [
    ["local method", Set, foreign.Set, foreign.receiver],
    ["foreign method", foreign.Set, Set, local],
  ]) {
    const result = Reflect.apply(methodRealm.prototype[name], receiver, [local]);
    const proto = Object.getPrototypeOf(result);
    console.log(name, label, "methodRealm", proto === methodRealm.prototype, "receiverRealm", proto === receiverRealm.prototype);
  }
}
