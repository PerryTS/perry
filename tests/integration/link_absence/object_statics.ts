// HWS hook: js_runtime_install_object_statics
// HWS prefixes: perry_runtime::object::global_this::bigint_promise::object_
const O: any = Object;
console.log(O.keys({ a: 1, b: 2 }).join(","), O.name);
const { entries } = Object;
console.log(entries({ c: 3 }).join(";"));
console.log((({}) as any).constructor.is(1, 1));
