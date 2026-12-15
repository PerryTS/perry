// A default-exported `class Item` imported as `D`, next to a local class
// that is also named `Item`.
import D from "../../../fixtures/programs/_helpers/class_alias_shadow/default_item.ts";

class Item { other = 2; label(a = "a", b = "b"): string { return "local.Item:" + a + b; } }
const d = new D();
const i = new Item();
console.log(JSON.stringify(d), JSON.stringify(i));
console.log(Object.keys(d).join(","), Object.keys(i).join(","));
console.log(d.label(), d.label("x"), i.label(), i.label("x"));
console.log(d instanceof D, i instanceof D, d.constructor.name, i.constructor.name);
