// HWS hook: js_runtime_install_byte_dispatch
// HWS prefixes: perry_runtime::object::typed_array_proto_thunks::dispatch_installed_|perry_runtime::object::typed_array_proto_thunks::fill_typed_array_|perry_runtime::object::typed_array_proto_thunks::install_typed_array_
const names: any = { U8: Uint8Array };
const bytes = new names.U8([3, 1, 2]);
const method: any = "toSorted";
console.log(bytes[method]().join(","), Buffer.from("perry").toString("hex"));
