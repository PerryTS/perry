// HWS hook: js_runtime_install_process_stdio
// HWS prefixes: js_process_stdout|js_process_stderr|js_process_stdin|perry_runtime::os::is_process_output_stream
const out: any = process.stdout;
out.write("written\n");
console.log(typeof process.stderr.write, typeof process.stdin.on);
