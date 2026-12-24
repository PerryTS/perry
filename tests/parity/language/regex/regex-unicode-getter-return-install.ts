const __e = /q/;
__e.test("z");
const k = ["match"][0];
const o = {
  get m() {
    return (String.prototype as any)[k];
  },
};
const found = o.m.call("xa", "(?<α>a)");
console.log(found ? found.groups["α"] : found);
