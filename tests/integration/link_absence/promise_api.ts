// HWS hook: js_runtime_install_promise_api
// HWS prefixes: perry_runtime::promise::spec_combinators::run_installed_combinator|perry_runtime::promise::async_step::array_from_async|perry_runtime::object::native_call_method::promise_methods::
const P: any = Promise;
const first = new P((resolve: any) => resolve(1));
P.all([first, 2]).then((values: number[]) => console.log(values.join(",")));
Array.fromAsync([3, 4]).then((values) => console.log(values.join(",")));
