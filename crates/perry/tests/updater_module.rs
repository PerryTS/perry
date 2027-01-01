//! `perry/updater` in compiled programs: what it installs and what it refuses.
//! The server listens on 127.0.0.1, and every other address is refused before
//! a connection.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP: &str = include_str!("fixtures/updater_app.ts");
const STATE: &str = match cfg!(target_os = "macos") {
    true => "Library/Application Support/updater-test",
    false => "updater-test",
};
const ARMED: &str = r#"{"restartCount":0,"state":"armed"}"#;

#[derive(Clone)]
enum Answer {
    Body(Vec<u8>),
    /// Half of the body, and then the connection ends.
    Cut(Vec<u8>),
    /// The body again and again, for as long as somebody reads it.
    Endless(Vec<u8>),
    Redirect(String),
}

struct Server {
    origin: String,
    answers: Arc<Mutex<HashMap<String, Answer>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let answers: Arc<Mutex<HashMap<String, Answer>>> = Arc::default();
        let known = answers.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                    match socket.read(&mut buffer) {
                        Ok(count) if count > 0 => request.extend_from_slice(&buffer[..count]),
                        _ => break,
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("").to_string();
                let answer = known.lock().unwrap().get(&path).cloned();
                let (head, body) = match &answer {
                    Some(Answer::Body(body) | Answer::Endless(body)) => {
                        ("200 OK".to_string(), &body[..])
                    }
                    Some(Answer::Cut(body)) => ("200 OK".to_string(), &body[..body.len() / 2]),
                    Some(Answer::Redirect(to)) => (format!("302 Found\r\nLocation: {to}"), &[][..]),
                    None => ("404 Not Found".to_string(), &[][..]),
                };
                let length = match &answer {
                    Some(Answer::Cut(whole)) => whole.len(),
                    _ => body.len(),
                };
                let endless = matches!(answer, Some(Answer::Endless(_)));
                let length = match endless {
                    true => String::new(),
                    false => format!("Content-Length: {length}\r\n"),
                };
                let head = format!("HTTP/1.1 {head}\r\n{length}Connection: close\r\n\r\n");
                let _ = socket.write_all(head.as_bytes());
                while socket.write_all(body).is_ok() && endless {}
            }
        });
        Self { origin, answers }
    }

    fn set(&self, path: &str, answer: Answer) {
        self.answers.lock().unwrap().insert(path.into(), answer);
    }
}

fn perry(args: &[&str], dir: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run perry");
    assert!(output.status.success(), "{args:?}\n{}", text(&output));
    String::from_utf8(output.stdout).unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn compile(source: &str, name: &str, dir: &Path) -> PathBuf {
    let entry = dir.join(format!("{name}.ts"));
    let binary = dir.join(format!("{name}.exe"));
    std::fs::write(&entry, source).unwrap();
    let (entry, out) = (entry.to_str().unwrap(), binary.to_str().unwrap());
    perry(&["compile", "--no-cache", entry, "-o", out], dir);
    binary
}

/// The public key of a new pair in `file`.
fn new_key(file: &str, dir: &Path) -> String {
    perry(&["updater", "keygen", "--output", file], dir);
    let pair = std::fs::read(dir.join(file)).unwrap();
    let pair: serde_json::Value = serde_json::from_slice(&pair).unwrap();
    pair["public_key"].as_str().unwrap().to_string()
}

struct Bench {
    dir: tempfile::TempDir,
    server: Server,
    old: Vec<u8>,
    new: Vec<u8>,
    key: String,
}

/// One installation of the old program, with a state directory of its own.
struct Installed<'a> {
    bench: &'a Bench,
    dir: tempfile::TempDir,
    exe: PathBuf,
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let build = |version: &str, name: &str| {
            let binary = compile(
                &APP.replacen("9.9.9\";", &format!("{version}\";"), 1),
                name,
                dir.path(),
            );
            std::fs::read(binary).unwrap()
        };
        let (old, new) = (build("1.0.0", "old"), build("1.0.1", "new"));
        let key = new_key("key.json", dir.path());
        new_key("other.json", dir.path());
        let server = Server::start();
        server.set("/app", Answer::Body(new.clone()));
        Self {
            dir,
            server,
            old,
            new,
            key,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.server.origin)
    }

    /// The manifest entry of `program` as `perry updater sign` states it.
    fn sign(&self, program: &[u8], version: &str, key: &str) -> serde_json::Value {
        let file = self.dir.path().join("to-sign");
        std::fs::write(&file, program).unwrap();
        let file = file.to_str().unwrap();
        let args = [
            "updater",
            "sign",
            "--binary",
            file,
            "--version",
            version,
            "--secret-key",
            key,
        ];
        let fields: serde_json::Value =
            serde_json::from_str(&perry(&args, self.dir.path())).unwrap();
        serde_json::json!({
            "url": self.url("/app"),
            "sha256": fields["sha256"],
            "signature": fields["signature"],
            "size": program.len(),
        })
    }

    fn offer(&self, version: &str, asset: &serde_json::Value) {
        self.offer_as(2, version, asset);
    }

    fn offer_as(&self, schema: u32, version: &str, asset: &serde_json::Value) {
        let os = match std::env::consts::OS {
            "macos" => "darwin",
            os => os,
        };
        let manifest = serde_json::json!({
            "schemaVersion": schema,
            "version": version,
            "pubDate": "2030-01-31T10:00:00Z",
            "notes": "",
            "platforms": { format!("{os}-{}", std::env::consts::ARCH): asset },
        });
        self.server
            .set("/manifest", Answer::Body(manifest.to_string().into_bytes()));
    }

    fn install(&self) -> Installed<'_> {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("app.exe");
        std::fs::write(&exe, &self.old).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Installed {
            bench: self,
            dir,
            exe,
        }
    }

    /// What a fresh installation prints for the update at `/manifest`, which it
    /// must not install.
    fn refused(&self) -> String {
        let app = self.install();
        let output = app.run(&[("MANIFEST", &self.url("/manifest"))]);
        app.assert_untouched();
        output
    }
}

impl Installed<'_> {
    fn command(&self, env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(&self.exe);
        for name in ["MANIFEST", "SKIP_DOWNLOAD", "CRASH", "HOLD", "APPIMAGE"] {
            command.env_remove(name);
        }
        for name in ["HOME", "LOCALAPPDATA", "XDG_STATE_HOME"] {
            command.env(name, self.dir.path());
        }
        command
            .env("PERRY_APP_ID", "updater-test")
            .env("STARTED", self.started_file())
            .env("KEY", &self.bench.key)
            .envs(env.iter().copied());
        command
    }

    fn start(&self, env: &[(&str, &str)]) -> Child {
        let mut command = self.command(env);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().unwrap()
    }

    fn run(&self, env: &[(&str, &str)]) -> String {
        text(&self.start(env).wait_with_output().unwrap())
    }

    fn wait_for_starts(&self, versions: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.started() != versions {
            assert!(Instant::now() < deadline, "{}", self.started());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn started_file(&self) -> PathBuf {
        self.dir.path().join("started")
    }

    fn started(&self) -> String {
        std::fs::read_to_string(self.started_file()).unwrap_or_default()
    }

    fn beside(&self, suffix: &str) -> PathBuf {
        PathBuf::from(format!("{}{suffix}", self.exe.display()))
    }

    fn sentinel(&self) -> Option<PathBuf> {
        let mut dirs = vec![self.dir.path().to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.ends_with("updater.sentinel") {
                    return Some(path);
                }
            }
        }
        None
    }

    /// Neither half a download nor a replaced program.
    fn assert_no_leftovers(&self) {
        for entry in std::fs::read_dir(self.dir.path()).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(!name.ends_with(".tmp"), "{name}");
            assert!(!name.contains(".replaced-"), "{name}");
        }
    }

    fn assert_untouched(&self) {
        assert!(
            std::fs::read(&self.exe).unwrap() == self.bench.old,
            "the program changed"
        );
        assert!(!self.beside(".prev").exists());
        self.assert_no_leftovers();
        assert_eq!(self.sentinel(), None);
        assert_eq!(self.started(), "1.0.0\n");
    }
}

#[test]
fn an_update_is_installed_only_when_every_check_passes() {
    let bench = Bench::new();
    let good = bench.sign(&bench.new, "1.0.1", "key.json");
    let with = |field: &str, value: &str| {
        let mut asset = good.clone();
        asset[field] = value.into();
        asset
    };

    // The download breaks off in the middle.
    bench.offer("1.0.1", &good);
    bench.server.set("/app", Answer::Cut(bench.new.clone()));
    let output = bench.refused();
    assert!(
        output.contains("download:") && output.contains("staged: false"),
        "{output}"
    );
    assert!(output.contains("got no file"), "{output}");

    // More than the manifest states, then less.
    bench.server.set("/app", Answer::Endless(bench.new.clone()));
    let output = bench.refused();
    assert!(
        output.contains("download: updater: the download is longer than"),
        "{output}"
    );
    assert!(output.contains("staged: false"), "{output}");
    bench
        .server
        .set("/app", Answer::Body(bench.new[1..].into()));
    let output = bench.refused();
    assert!(
        output.contains("download: updater: the download has"),
        "{output}"
    );

    // A manifest of version 1.
    bench.offer_as(1, "1.0.1", &good);
    let output = bench.refused();
    assert!(
        output.contains("error: updater: the manifest must have schemaVersion 2 (got 1)"),
        "{output}"
    );
    bench.offer("1.0.1", &good);

    // Another file than the signed one, then one whose hash the manifest states.
    let mut changed = bench.new.clone();
    *changed.last_mut().unwrap() ^= 1;
    bench.server.set("/app", Answer::Body(changed.clone()));
    let output = bench.refused();
    assert!(
        output.contains("download: updater: SHA-256 mismatch"),
        "{output}"
    );
    assert!(output.contains("staged: false"), "{output}");
    let hash = bench.sign(&changed, "1.0.1", "other.json");
    bench.offer("1.0.1", &with("sha256", hash["sha256"].as_str().unwrap()));
    let output = bench.refused();
    assert!(
        output.contains("download: updater: Ed25519 signature"),
        "{output}"
    );
    assert!(output.contains("staged: false"), "{output}");
    bench.server.set("/app", Answer::Body(bench.new.clone()));

    // The key of somebody else.
    bench.offer("1.0.1", &bench.sign(&bench.new, "1.0.1", "other.json"));
    let output = bench.refused();
    assert!(
        output.contains("download: updater: Ed25519 signature"),
        "{output}"
    );

    // The same version, an older one, and an older one under a new number.
    for version in ["1.0.0", "0.9.0", "1.0.0-beta.1"] {
        bench.offer(version, &bench.sign(&bench.new, version, "key.json"));
        assert_eq!(bench.refused(), "nothing newer\n", "{version}");
    }
    bench.offer("1.0.1", &bench.sign(&bench.new, "0.9.0", "key.json"));
    let output = bench.refused();
    assert!(
        output.contains("download: updater: Ed25519 signature"),
        "{output}"
    );

    // Plain http, also behind a redirect.
    let plain = "http://updates.example/app";
    let app = bench.install();
    let output = app.run(&[("MANIFEST", plain)]);
    assert!(
        output.contains("error: updater: manifest URL must use https://"),
        "{output}"
    );
    app.assert_untouched();
    bench.server.set("/moved", Answer::Redirect(plain.into()));
    let app = bench.install();
    let output = app.run(&[("MANIFEST", &bench.url("/moved"))]);
    assert!(
        output.contains("error: updater: manifest URL must use https://"),
        "{output}"
    );
    app.assert_untouched();
    for url in [plain, &bench.url("/moved")] {
        bench.offer("1.0.1", &with("url", url));
        let output = bench.refused();
        assert!(
            output.contains("download: updater: asset URL must use https://"),
            "{output}"
        );
    }
    bench.server.set("/loop", Answer::Redirect("/loop".into()));
    bench.offer("1.0.1", &with("url", &bench.url("/loop")));
    let output = bench.refused();
    assert!(output.contains("too many redirects"), "{output}");

    // A file that no download put there.
    bench.offer("1.0.1", &good);
    let app = bench.install();
    std::fs::write(app.beside(".staged"), &changed).unwrap();
    let skip = [
        ("MANIFEST", &*bench.url("/manifest")),
        ("SKIP_DOWNLOAD", "1"),
    ];
    let output = app.run(&skip);
    assert!(
        output.contains("error: updater: SHA-256 mismatch"),
        "{output}"
    );
    app.assert_untouched();

    // The signed program, behind a redirect that stays on this computer.
    bench.server.set("/latest", Answer::Redirect("/app".into()));
    bench.offer("1.0.1", &with("url", &bench.url("/latest")));
    let app = bench.install();
    let output = app.run(&[("MANIFEST", &bench.url("/manifest"))]);
    assert!(
        output.starts_with("offered 1.0.1\ndownloaded true\n"),
        "{output}"
    );
    app.wait_for_starts("1.0.0\n1.0.1\n");
    assert!(std::fs::read(&app.exe).unwrap() == bench.new, "{output}");
    assert!(std::fs::read(app.beside(".prev")).unwrap() == bench.old);

    // An installed version that crashes: its second start brings the old one
    // back, which works from then on.
    for crash in ["abort 1.0.1", "throw 1.0.1"] {
        let app = bench.install();
        let manifest = bench.url("/manifest");
        app.run(&[("MANIFEST", &manifest), ("CRASH", crash)]);
        app.wait_for_starts("1.0.0\n1.0.1\n");
        // The first start is a process of its own, and still has to crash.
        std::thread::sleep(Duration::from_secs(1));
        assert!(app.sentinel().is_some(), "{crash}");
        let output = app.run(&[("CRASH", crash)]);
        assert!(
            std::fs::read(&app.exe).unwrap() == bench.old,
            "{crash}: {output}"
        );
        assert_eq!(app.sentinel(), None, "{crash}");
        assert_eq!(app.run(&[]), "", "{crash}");
        assert!(app.started().ends_with("1.0.1\n1.0.0\n"), "{crash}");
        app.assert_no_leftovers();
    }

    // The new version crashes at each start: the second one brings the old back.
    let app = bench.install();
    std::fs::write(&app.exe, &bench.new).unwrap();
    std::fs::write(app.beside(".prev"), &bench.old).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(app.beside(".prev"), mode).unwrap();
    }
    let state = app.dir.path().join(STATE);
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("updater.sentinel"), ARMED).unwrap();
    app.run(&[("CRASH", "abort 1.0.1")]);
    assert!(std::fs::read(&app.exe).unwrap() == bench.new);
    assert!(app.sentinel().is_some());
    let output = app.run(&[("CRASH", "abort 1.0.1")]);
    assert!(std::fs::read(&app.exe).unwrap() == bench.old, "{output}");
    assert_eq!(app.sentinel(), None);

    // While the first copy of a new version runs, more copies are no crashes.
    let app = bench.install();
    std::fs::write(&app.exe, &bench.new).unwrap();
    std::fs::write(app.beside(".prev"), &bench.old).unwrap();
    let state = app.dir.path().join(STATE);
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("updater.sentinel"), ARMED).unwrap();
    let release = app.dir.path().join("release");
    let hold = [("HOLD", release.to_str().unwrap())];
    let first = app.start(&hold);
    app.wait_for_starts("1.0.1\n");
    // The version is noted before the sentinel is counted.
    std::thread::sleep(Duration::from_secs(1));
    app.run(&[("CRASH", "abort 1.0.1")]);
    app.run(&[("CRASH", "abort 1.0.1")]);
    assert!(std::fs::read(&app.exe).unwrap() == bench.new);
    assert!(app.beside(".prev").exists());
    std::fs::write(&release, "").unwrap();
    assert_eq!(text(&first.wait_with_output().unwrap()), "");
    assert_eq!(app.sentinel(), None);

    // One copy updates while another runs; then both update at once.
    let app = bench.install();
    let release = app.dir.path().join("release");
    let manifest = bench.url("/manifest");
    let old = app.start(&[("HOLD", release.to_str().unwrap())]);
    app.wait_for_starts("1.0.0\n");
    app.run(&[("MANIFEST", &manifest)]);
    app.wait_for_starts("1.0.0\n1.0.0\n1.0.1\n");
    assert!(std::fs::read(&app.exe).unwrap() == bench.new);
    std::fs::write(&release, "").unwrap();
    assert_eq!(text(&old.wait_with_output().unwrap()), "");

    let app = bench.install();
    let copies = [(); 2].map(|()| app.start(&[("MANIFEST", &manifest)]));
    let output = copies.map(|copy| text(&copy.wait_with_output().unwrap()));
    for output in &output {
        assert!(!output.contains("error:"), "{output}");
        assert!(!output.contains("download:"), "{output}");
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.started().contains("1.0.1\n") {
        assert!(Instant::now() < deadline, "{output:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(std::fs::read(&app.exe).unwrap() == bench.new, "{output:?}");
    assert!(std::fs::read(app.beside(".prev")).unwrap() == bench.old);
    app.assert_no_leftovers();

    // What a process that was ended left behind goes at the next start.
    let app = bench.install();
    for name in [".staged.4294967295.tmp", ".prev.replaced-1-0", ".old"] {
        std::fs::write(app.beside(name), "").unwrap();
    }
    app.run(&[]);
    app.assert_no_leftovers();
    assert!(app.beside(".old").exists());

    // A signed file that the system refuses to start: the old version stays.
    // Linux hands what is no program to a shell, which starts.
    #[cfg(any(windows, target_os = "macos"))]
    {
        // On macOS the header of a program for a PowerPC.
        let broken = match cfg!(windows) {
            true => b"no program".to_vec(),
            false => [0xfeed_facf_u32, 0x0100_0012, 0, 2, 0, 0, 0, 0]
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .chain([0; 4096])
                .collect(),
        };
        bench.offer("1.0.1", &bench.sign(&broken, "1.0.1", "key.json"));
        bench.server.set("/app", Answer::Body(broken));
        let output = bench.refused();
        assert!(output.contains("the old version is back"), "{output}");
    }
}

/// A program in a folder that its user may not change.
#[test]
fn a_folder_without_write_permission_is_named_before_the_download() {
    let bench = Bench::new();
    bench.offer("1.0.1", &bench.sign(&bench.new, "1.0.1", "key.json"));
    let app = bench.install();
    let state = tempfile::tempdir().unwrap();
    let started = state.path().join("started");
    let _locked = Locked::new(app.dir.path());
    let mut probe = std::fs::File::options();
    probe.write(true).create(true);
    #[cfg(windows)]
    {
        // FILE_FLAG_BACKUP_SEMANTICS, as the program opens: with it no rule of a
        // folder holds back an administrator.
        use std::os::windows::fs::OpenOptionsExt;
        probe.custom_flags(0x0200_0000);
    }
    if probe.open(app.dir.path().join("probe")).is_ok() {
        // root and an administrator may write everywhere.
        return;
    }
    let mut command = app.command(&[("MANIFEST", &bench.url("/manifest"))]);
    for name in ["HOME", "LOCALAPPDATA", "XDG_STATE_HOME"] {
        command.env(name, state.path());
    }
    let output = text(&command.env("STARTED", &started).output().unwrap());
    assert!(!output.contains("downloaded"), "{output}");
    assert_eq!(
        output.matches("updater: no permission to write in").count(),
        2,
        "{output}"
    );
    assert!(std::fs::read(&app.exe).unwrap() == bench.old);
    assert_eq!(std::fs::read_dir(app.dir.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read_to_string(started).unwrap(), "1.0.0\n");
}

/// Takes the permission to create files in a directory until it is dropped.
struct Locked<'a>(&'a Path);

impl<'a> Locked<'a> {
    fn new(dir: &'a Path) -> Self {
        Self::set(dir, true);
        Self(dir)
    }

    fn set(dir: &Path, locked: bool) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if locked { 0o555 } else { 0o755 };
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(windows)]
        {
            // S-1-1-0 is everyone, in each language of Windows.
            let change = match locked {
                true => ["/deny", "*S-1-1-0:(WD,AD,DC)"],
                false => ["/remove:d", "*S-1-1-0"],
            };
            let output = Command::new("icacls").arg(dir).args(change).output();
            assert!(output.unwrap().status.success());
        }
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        Self::set(self.0, false);
    }
}

/// Every form of import, and a copied `@perry/updater` that imports the native
/// functions by name.
#[test]
fn every_import_form_reaches_the_updater() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("node_modules/@perry/updater");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@perry/updater","version":"0.1.0","main":"src/index.ts","perry":{"nativeModule":true}}"#,
    )
    .unwrap();
    std::fs::write(
        package.join("src/index.ts"),
        r#"import { compareVersions as nativeCompare } from "perry/updater";
export async function checkForUpdate(): Promise<string> {
  return "copied " + nativeCompare("1.0.0", "2.0.0");
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("forward.ts"),
        r#"export { checkForUpdate as check, compareVersions as compare } from "perry/updater";
export * from "perry/updater";
"#,
    )
    .unwrap();
    let source = r#"
import { checkForUpdate, compareVersions } from "perry/updater";
import * as updater from "perry/updater";
import { checkForUpdate as copied } from "@perry/updater";
import { check, compare, markHealthy } from "./forward";

const wrong = { manifestUrl: "http://updates.example/", publicKey: "", currentVersion: "1.0.0" };
const refusal = (f: any) => f(wrong).then(() => "accepted", (e: Error) => e.message.slice(0, 40));
async function main() {
  console.log(await refusal(checkForUpdate));
  console.log(await refusal(updater.checkForUpdate));
  console.log(await refusal(check));
  const later = await import("perry/updater");
  console.log(await refusal(later.checkForUpdate));
  console.log(compareVersions("1.0.0", "1.0.1"), updater.compareVersions("1.0.1", "1.0.0"));
  console.log(compare("1.0.0", "1.0.0"), later.compareVersions("x", "1.0.0"));
  console.log(updater.checkForUpdate === checkForUpdate, typeof markHealthy, updater.getExePath() !== "");
  console.log(await copied());
}
main();
"#;
    let binary = compile(source, "main", dir.path());
    let output = Command::new(binary).output().unwrap();
    let line = &"updater: manifest URL must use https:// (got"[..40];
    assert_eq!(
        text(&output),
        format!("{line}\n{line}\n{line}\n{line}\n-1 1\n0 -2\ntrue function true\ncopied -1\n")
    );
}
