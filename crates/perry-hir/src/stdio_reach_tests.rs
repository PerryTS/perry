use super::reaches_stdio_value;

fn reaches(source: &str) -> bool {
    let module = perry_parser::parse_typescript(source, "stdio.ts").unwrap();
    let lowered = crate::lower_module(&module, "stdio", "stdio.ts").unwrap();
    reaches_stdio_value(&lowered)
}

#[test]
fn write_only_sites_hold_no_stream() {
    for source in [
        "process.stdout.write('x\\n');",
        "console.log('x');",
        "process.stdout.on('resize', () => {});",
        "const n = process.stdout.columns; const t = process.stdout.isTTY; console.log(n, t, process.argv.length);",
        "function f(s: string) { process.stdout.write(s); } f('x');",
        "console.log(process.platform, process.pid);",
        "console.log(globalThis.process.platform);",
        "import { createRequire } from 'node:module'; createRequire('/a')('fs');",
    ] {
        assert!(!reaches(source), "{source}");
    }
}

#[test]
fn value_uses_hold_a_stream() {
    for source in [
        "const o = process.stdout; o.write('x');",
        "process['std' + 'out'].write('x');",
        "console.log(Object.keys(process).length);",
        "const p = process; p.stdout.write('x');",
        "process.stderr.write('x');",
        "process.stdin.on('data', (d) => console.log(d));",
        "const s = process.stdout.on('resize', () => {}); console.log(typeof s);",
        "globalThis.process.stdout.write('x');",
        "f(process.stdout); function f(s: any) { s.write('x'); }",
        "console.log(typeof (console as any)._stdout);",
        "const c: any = console; c._stderr.write('x');",
        "const key = '_stdout'; const c: any = console; c[key].write('x');",
        "function f(k: string) { return (console as any)[k]; } f('_stderr');",
        "import { createRequire } from 'node:module'; createRequire('/a')('process');",
        "import { createRequire } from 'node:module'; const r = createRequire('/a'); r('node:process');",
        "const load = (import.meta as any).require; load('process').stderr;",
    ] {
        assert!(reaches(source), "{source}");
    }
}
