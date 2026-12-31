// HWS hook: js_runtime_install_native_globals
// HWS prefixes: perry_runtime::object::native_module_dispatch::installed_|perry_runtime::object::native_module::installed_|perry_runtime::object::native_module::callable_exports::installed_|perry_runtime::object::native_module::module_keys::installed_
import * as path from "node:path";
const members: any = path;
console.log(Object.keys(members).includes("join"), members["join"]("a", "b"), typeof globalThis.Buffer);
