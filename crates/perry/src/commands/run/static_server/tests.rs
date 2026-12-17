use super::*;
use std::io::Read;

fn site() -> (tempfile::TempDir, PathBuf) {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("site");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("index.html"), "<html>").unwrap();
    fs::write(root.join("app.wasm"), [0, b'a', b's', b'm']).unwrap();
    fs::write(root.join("sub/host.js"), "export {};").unwrap();
    fs::write(outer.path().join("secret.txt"), "secret").unwrap();
    let root = root.canonicalize().unwrap();
    (outer, root)
}

fn get(root: &Path, request: &str) -> (Response, bool) {
    respond(root, request.as_bytes(), 4000)
}

fn request(method: &str, target: &str) -> String {
    format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:4000\r\n\r\n")
}

#[test]
fn files_are_found_below_the_root() {
    let (_outer, root) = site();
    for (target, file) in [
        ("/", "index.html"),
        ("/index.html", "index.html"),
        ("/sub/host.js", "sub/host.js"),
        ("/./app.wasm", "app.wasm"),
        ("/app.wasm?cache=1#frag", "app.wasm"),
        ("/sub/host%2ejs", "sub/host.js"),
    ] {
        assert_eq!(resolve(&root, target), Ok(root.join(file)), "{target}");
    }
    assert_eq!(resolve(&root, "/sub"), Err(404));
    assert_eq!(resolve(&root, "/missing.js"), Err(404));
}

#[test]
fn no_path_leaves_the_root() {
    let (_outer, root) = site();
    for target in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/%2E%2E%2Fsecret.txt",
        "/sub/..%2f..%2fsecret.txt",
        "/sub/%2e%2e/%2e%2e/secret.txt",
    ] {
        assert_eq!(resolve(&root, target), Err(403), "{target}");
    }
    let host_specific = if cfg!(windows) { 403 } else { 404 };
    for target in [
        "/..\\secret.txt",
        "/%5c..%5csecret.txt",
        "/C:/Windows/win.ini",
    ] {
        assert_eq!(resolve(&root, target), Err(host_specific), "{target}");
    }
    for target in ["//secret.txt", "///etc/passwd", "/%2fetc/passwd"] {
        assert_eq!(resolve(&root, target), Err(404), "{target}");
    }
    for target in [
        "/%00",
        "/%zz",
        "/%2",
        "/%ff",
        "relative",
        "http://host/x",
        "*",
    ] {
        assert_eq!(resolve(&root, target), Err(400), "{target}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_name_may_hold_a_colon_or_backslash_off_windows() {
    let (_outer, root) = site();
    fs::write(root.join("demo:one.wasm"), "m").unwrap();
    fs::write(root.join("a\\b.js"), "j").unwrap();
    assert_eq!(
        resolve(&root, "/demo:one.wasm"),
        Ok(root.join("demo:one.wasm"))
    );
    assert_eq!(
        resolve(&root, "/demo%3Aone.wasm"),
        Ok(root.join("demo:one.wasm"))
    );
    assert_eq!(resolve(&root, "/a%5Cb.js"), Ok(root.join("a\\b.js")));
    assert_eq!(resolve(&root, "/..%5Csecret.txt"), Err(404));
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_lead_out_of_the_root() {
    let (outer, root) = site();
    std::os::unix::fs::symlink(outer.path().join("secret.txt"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(outer.path(), root.join("up")).unwrap();
    assert_eq!(resolve(&root, "/link.txt"), Err(403));
    assert_eq!(resolve(&root, "/up/secret.txt"), Err(403));
    assert_eq!(resolve(&root, "/up"), Err(403));
    std::os::unix::fs::symlink(root.join("app.wasm"), root.join("inside.wasm")).unwrap();
    assert_eq!(resolve(&root, "/inside.wasm"), Ok(root.join("app.wasm")));
}

#[test]
fn only_get_and_head_are_served() {
    let (_outer, root) = site();
    let (response, head_only) = get(&root, &request("GET", "/app.wasm"));
    assert_eq!((response.status, head_only), (200, false));
    assert_eq!(response.body, [0, b'a', b's', b'm']);
    let (response, head_only) = get(&root, &request("HEAD", "/app.wasm"));
    assert_eq!(
        (response.status, head_only, response.body.len()),
        (200, true, 4)
    );
    for method in [
        "POST", "PUT", "DELETE", "OPTIONS", "CONNECT", "TRACE", "PATCH", "get",
    ] {
        let (response, _) = get(&root, &request(method, "/index.html"));
        assert_eq!((response.status, response.allow), (405, true), "{method}");
    }
}

#[test]
fn a_request_must_name_the_loopback_host() {
    let (_outer, root) = site();
    for host in ["127.0.0.1:4000", "localhost:4000", "LOCALHOST:4000"] {
        let raw = format!("GET /index.html HTTP/1.1\r\nHost: {host}\r\n\r\n");
        assert_eq!(get(&root, &raw).0.status, 200, "{host}");
    }
    for raw in [
        "GET /index.html HTTP/1.1\r\nHost: evil.example:4000\r\n\r\n",
        "GET /index.html HTTP/1.1\r\nHost: 127.0.0.1:4001\r\n\r\n",
        "GET /index.html HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET /index.html HTTP/1.1\r\n\r\n",
    ] {
        assert_eq!(get(&root, raw).0.status, 403, "{raw:?}");
    }
    assert_eq!(get(&root, "GET /index.html\r\n\r\n").0.status, 400);
    assert_eq!(
        get(
            &root,
            "GET /index.html HTTP/2\r\nHost: 127.0.0.1:4000\r\n\r\n"
        )
        .0
        .status,
        400
    );
}

#[test]
fn content_types_let_the_page_stream_its_module() {
    for (name, expected) in [
        ("index.html", "text/html; charset=utf-8"),
        ("perry-host.js", "text/javascript; charset=utf-8"),
        ("app.wasm", "application/wasm"),
        ("data.json", "application/json"),
        ("style.css", "text/css; charset=utf-8"),
        ("logo.svg", "image/svg+xml"),
        ("blob.bin", "application/octet-stream"),
        ("noextension", "application/octet-stream"),
    ] {
        assert_eq!(content_type(Path::new(name)), expected, "{name}");
    }
}

fn exchange(server: &StaticServer, request: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(&server.addr).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).unwrap();
    out
}

#[test]
fn the_server_answers_over_a_socket_on_loopback() {
    let (_outer, root) = site();
    let server = StaticServer::start(&root).unwrap();
    assert!(server.addr.ip().is_loopback());
    let port = server.addr.port();
    let host = format!("Host: 127.0.0.1:{port}\r\n\r\n");

    let reply = String::from_utf8(exchange(
        &server,
        &format!("GET /app.wasm HTTP/1.1\r\n{host}"),
    ))
    .unwrap();
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    assert!(
        reply.contains("Content-Type: application/wasm\r\n"),
        "{reply}"
    );
    assert!(reply.contains("Content-Length: 4\r\n"), "{reply}");
    assert!(reply.ends_with("\r\n\r\n\0asm"), "{reply:?}");

    let reply = String::from_utf8(exchange(
        &server,
        &format!("HEAD /app.wasm HTTP/1.1\r\n{host}"),
    ))
    .unwrap();
    assert!(
        reply.contains("Content-Length: 4\r\n") && reply.ends_with("\r\n\r\n"),
        "{reply:?}"
    );

    let reply = String::from_utf8(exchange(
        &server,
        &format!("POST /index.html HTTP/1.1\r\n{host}"),
    ))
    .unwrap();
    assert!(
        reply.starts_with("HTTP/1.1 405 ") && reply.contains("Allow: GET, HEAD\r\n"),
        "{reply}"
    );

    let reply = String::from_utf8(exchange(
        &server,
        &format!("GET /../secret.txt HTTP/1.1\r\n{host}"),
    ))
    .unwrap();
    assert!(
        reply.starts_with("HTTP/1.1 403 ") && !reply.contains("secret"),
        "{reply}"
    );

    let reply = String::from_utf8(exchange(
        &server,
        "GET / HTTP/1.1\r\nHost: evil.example\r\n\r\n",
    ))
    .unwrap();
    assert!(reply.starts_with("HTTP/1.1 403 "), "{reply}");
}
