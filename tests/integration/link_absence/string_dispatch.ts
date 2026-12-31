// HWS hook: js_runtime_install_string_dispatch
// HWS prefixes: perry_runtime::object::native_call_method::string_methods::dispatch_installed
const text: any = JSON.parse('"Perry"');
const method: any = "toUpperCase";
console.log(text[method](), [..."añb"].length);
