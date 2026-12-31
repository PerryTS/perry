// HWS hook: js_runtime_install_iterator_helpers
// HWS prefixes: perry_runtime::iterator_helpers::iterator_helper_next|perry_runtime::iterator_helpers::dispatch_|perry_runtime::iterator_helpers::install_|perry_runtime::iterator_helpers::maybe_dispatch_
function* numbers() { yield 1; yield 2; yield 3; }
const helper: any = numbers().filter((n) => n > 1).map((n) => n * 2);
console.log(helper.next().value, helper.toArray().join(","), typeof Iterator.from);
