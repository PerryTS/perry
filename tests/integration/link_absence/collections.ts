// HWS hook: js_runtime_install_collection_dispatch
// HWS prefixes: js_map_alloc|js_set_alloc|js_map_foreach|js_set_foreach|js_weakref_new|js_finreg_new
const names: any = { M: Map, S: Set, R: WeakRef };
const map = new names.M([["a", 1], ["b", 2]]);
map.forEach((value: number, key: string) => console.log(key, value));
console.log([...new names.S([3, 3, 4])].join(","));
const target = { live: true };
console.log(new names.R(target).deref() === target);
