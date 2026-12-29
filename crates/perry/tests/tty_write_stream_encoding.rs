//! `process.stdout.setDefaultEncoding()` is no default of another stream on the
//! same terminal. Only a terminal can be the descriptor of `tty.WriteStream`, so
//! no parity case can hold this. The expected lines are Node's.
//! The setter is borrowed: `process.stdout` of a terminal does not inherit it here.

#![cfg(unix)]

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::fd::FromRawFd;
use std::process::{Command, Stdio};
use std::ptr::null_mut;

const DERIVED: &str = r#"
import { Writable } from "node:stream";
import tty from "node:tty";
const stdout = process.stdout as any;
const stderr = process.stderr as any;
const other = new tty.WriteStream(1) as any;
const setDefault = Writable.prototype.setDefaultEncoding;
setDefault.call(stdout, "hex");
stdout.write("6f6e650a", "");
other.write("0a0a\n", "");
stdout.write.call(new Proxy(other, {}), "74776f0a\n");
stdout.write.call(new Proxy(stdout, {}), "74776f0a");
Object.create(other).write("666f\n");
Object.create(new Proxy(stdout, {})).write("7468720a");
const onStdout = Object.create(stderr);
Object.defineProperty(onStdout, "fd", { value: 1 });
onStdout.write("7373\n");
const onStderr = Object.create(stdout);
Object.defineProperty(onStderr, "fd", { value: 2 });
onStderr.write("666f750a");
setDefault.call(stdout, "utf8");
stdout.write("done\n");
"#;

const SOURCE: &str = r#"
import { Writable } from "node:stream";
import tty from "node:tty";
const stdout = process.stdout as any;
const other = new tty.WriteStream(1) as any;
Writable.prototype.setDefaultEncoding.call(stdout, "hex");
stdout.write("6f6e650a");
other.write("74776f0a\n");
stdout.write.call(other, "0a0a\n");
Object.create(stdout).write("74776f0a");
Writable.prototype.setDefaultEncoding.call(stdout, "utf8");
stdout.write("done\n");
"#;

/// The lines that `source` writes to a terminal that is its stdout and stderr.
fn terminal_lines(source_text: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("create fixture directory");
    let source = dir.path().join("encoding.ts");
    let binary = dir.path().join("encoding");
    std::fs::write(&source, source_text).expect("write fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .arg("compile")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .expect("compile fixture");
    assert!(output.status.success(), "{output:?}");

    let (mut master, mut slave) = (-1, -1);
    let rc = unsafe { libc::openpty(&mut master, &mut slave, null_mut(), null_mut(), null_mut()) };
    assert_eq!(rc, 0, "openpty failed: {}", std::io::Error::last_os_error());
    // SAFETY: openpty returned two fresh owned descriptors.
    let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    let mut child = Command::new(&binary)
        .stdin(Stdio::null())
        .stdout(Stdio::from(slave.try_clone().expect("share the terminal")))
        .stderr(Stdio::from(slave))
        .spawn()
        .expect("run fixture");
    let mut lines = Vec::new();
    // The read fails when the last descriptor of the terminal's other end closes.
    for line in BufReader::new(master).lines().map_while(Result::ok) {
        lines.push(line.trim_end_matches('\r').to_string());
        if lines.last().is_some_and(|line| line == "done") {
            break;
        }
    }
    assert!(child.wait().expect("wait for fixture").success());
    lines
}

#[test]
fn a_constructed_write_stream_has_not_the_default_encoding_of_stdout() {
    assert_eq!(
        terminal_lines(SOURCE),
        ["one", "74776f0a", "0a0a", "two", "done"]
    );
}

#[test]
fn a_write_has_the_default_encoding_of_the_stream_its_receiver_stands_for() {
    assert_eq!(
        terminal_lines(DERIVED),
        [
            "one", "0a0a", "74776f0a", "two", "666f", "thr", "7373", "fou", "done"
        ]
    );
}
