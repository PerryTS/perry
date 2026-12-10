// Regression test for #10835: a `static get`/`static set` on a class that closes over its factory's
// arguments read the capture from the class's DECLARATION-site slot instead of the receiver it was
// invoked on.
function serviceBase(id: string) {
  return class {
    static key = id
  }
}
function makeService(id: string, fields: Record<string, any>) {
  class ConfigTag extends serviceBase(id) {
    static fields = fields
    static get layer() { return { for: id } }
  }
  return ConfigTag
}

class Auth extends makeService("tag-Auth", { password: 1 }) {}
class Flags extends makeService("tag-Flags", { autoShare: 2 }) {}

console.log("Auth.key    =", Auth.key)
console.log("Flags.key   =", Flags.key)
console.log("Auth.layer  =", JSON.stringify(Auth.layer))
console.log("Flags.layer =", JSON.stringify(Flags.layer))
console.log("Auth.fields =", JSON.stringify(Auth.fields))
console.log("distinct    =", Auth.key !== Flags.key)
