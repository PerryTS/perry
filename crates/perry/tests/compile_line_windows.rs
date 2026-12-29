//! `perry compile` in a real Windows console: the progress line shows, the
//! output stays, and Ctrl-C ends the compile and takes the line away.
#![cfg(windows)]

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::Threading as threads;

/// Runs `perry` in a console of 100 columns; `keys` are typed once `after` is
/// on the screen. Returns what the console drew and the exit code.
fn in_console(folder: &Path, args: &str, typed: Option<(&str, &[u8])>) -> (String, u32) {
    let (input, mut keys) = std::io::pipe().unwrap();
    let (mut screen, output) = std::io::pipe().unwrap();
    let mut command: Vec<u16> = format!("\"{}\" {args}\0", env!("CARGO_BIN_EXE_perry"))
        .encode_utf16()
        .collect();
    let folder: Vec<u16> = folder.to_str().unwrap().encode_utf16().chain([0]).collect();
    // SAFETY: each test is a process of its own. A question about usage
    // statistics would wait for an answer.
    unsafe { std::env::set_var("PERRY_NO_TELEMETRY", "1") };
    unsafe { std::env::set_var("PERRY_NO_UPDATE_CHECK", "1") };
    // SAFETY: a child inherits that Ctrl-C is ignored, which some shells set.
    unsafe { SetConsoleCtrlHandler(None, 0) };
    // SAFETY: the calls get valid pointers that live until they return, and
    // the console outlives the process.
    unsafe {
        let mut console: HPCON = std::mem::zeroed();
        let size = COORD { X: 100, Y: 40 };
        let (read, write) = (input.as_raw_handle(), output.as_raw_handle());
        assert_eq!(CreatePseudoConsole(size, read, write, 0, &mut console), 0);
        drop((input, output));

        let mut length = 0;
        let none = std::ptr::null_mut();
        threads::InitializeProcThreadAttributeList(none, 1, 0, &mut length);
        let mut list = vec![0usize; length.div_ceil(size_of::<usize>())];
        let mut info: threads::STARTUPINFOEXW = std::mem::zeroed();
        info.StartupInfo.cb = size_of::<threads::STARTUPINFOEXW>() as u32;
        // Without it the child takes the redirected handles of the test.
        info.StartupInfo.dwFlags = threads::STARTF_USESTDHANDLES;
        info.lpAttributeList = list.as_mut_ptr().cast();
        let list = info.lpAttributeList;
        assert_ne!(
            threads::InitializeProcThreadAttributeList(list, 1, 0, &mut length),
            0
        );
        let attribute = threads::PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize;
        let (value, bytes) = (console as *const _, size_of::<HPCON>());
        let null = std::ptr::null_mut();
        assert_ne!(
            threads::UpdateProcThreadAttribute(
                list,
                0,
                attribute,
                value,
                bytes,
                null,
                std::ptr::null()
            ),
            0
        );
        let mut process: threads::PROCESS_INFORMATION = std::mem::zeroed();
        let started = threads::CreateProcessW(
            std::ptr::null(),
            command.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            threads::EXTENDED_STARTUPINFO_PRESENT,
            std::ptr::null(),
            folder.as_ptr(),
            &info.StartupInfo,
            &mut process,
        );
        assert_ne!(started, 0, "{}", std::io::Error::last_os_error());
        let _thread = OwnedHandle::from_raw_handle(process.hThread);
        let handle = OwnedHandle::from_raw_handle(process.hProcess);

        let (sender, drawn) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(n @ 1..) = screen.read(&mut buffer) {
                let _ = sender.send(buffer[..n].to_vec());
            }
        });
        let mut text = Vec::new();
        let mut typed = typed;
        let started = Instant::now();
        while threads::WaitForSingleObject(handle.as_raw_handle(), 20) != 0 {
            text.extend(drawn.try_iter().flatten());
            let shown = String::from_utf8_lossy(&text);
            assert!(started.elapsed() < Duration::from_secs(120), "{shown}");
            if let Some((_, input)) = typed.take_if(|(after, _)| shown.contains(*after)) {
                keys.write_all(input).unwrap();
            }
        }
        let mut code = 0;
        threads::GetExitCodeProcess(handle.as_raw_handle(), &mut code);
        // Closing the console writes what is left of it.
        std::thread::spawn(move || ClosePseudoConsole(console));
        while let Ok(more) = drawn.recv_timeout(Duration::from_secs(2)) {
            text.extend(more);
        }
        (String::from_utf8_lossy(&text).into_owned(), code)
    }
}

/// A program that takes some seconds.
fn program(folder: &Path) {
    let mut file = File::create(folder.join("main.ts")).unwrap();
    for i in 0..1500 {
        writeln!(
            file,
            "export function f{i}(a: number, b: string) {{ return b.length > a ? [a, {i}] : {{ b, a }}; }}"
        )
        .unwrap();
    }
    std::fs::write(folder.join("package.json"), "{}").unwrap();
}

#[test]
fn the_line_shows_and_the_result_stays() {
    let dir = tempfile::tempdir().unwrap();
    program(dir.path());
    let args = "compile main.ts --no-link --no-cache";
    let (text, code) = in_console(dir.path(), args, None);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("Compiling  "), "{text}");
    assert!(text.contains("%  "), "{text}");
    assert!(!text.contains("[perry] codegen"), "{text}");
    let end = text.rfind("Compiling  ").unwrap();
    assert!(text[end..].contains("\x1b["), "the line is cleared: {text}");
}

#[test]
fn an_error_is_whole_and_follows_the_line() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("año.ts"), "let ñ = ;\n").unwrap();
    let (text, code) = in_console(dir.path(), "compile año.ts", None);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("Expression expected"), "{text}");
    assert!(text.contains("año.ts:1:"), "{text}");
}

#[test]
fn ctrl_c_ends_the_compile() {
    let dir = tempfile::tempdir().unwrap();
    program(dir.path());
    let typed = Some(("Compiling  ", &b"\x03"[..]));
    let args = "compile main.ts --no-link --no-cache";
    let (text, code) = in_console(dir.path(), args, typed);
    assert_eq!(code, 0xC000_013A, "{text}");
    let end = text.rfind("Compiling  ").unwrap();
    assert!(text[end..].contains("\x1b["), "the line is cleared: {text}");
}
