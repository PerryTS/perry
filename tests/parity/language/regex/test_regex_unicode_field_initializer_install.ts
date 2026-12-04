const __e = /q/;
__e.test("z");
const k = ["match"][0];
class C {
  m = (String.prototype as any)[k];
}
const found = new C().m.call("xa", "(?<α>a)");
console.log(found ? found.groups["α"] : found);
