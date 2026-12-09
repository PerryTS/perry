//! An EventEmitter dispatches to listeners registered for its event key.
use super::*;

const PRELUDE: &str = r#"
    import { EventEmitter } from "events";
    class Server extends EventEmitter {}
    class Request {}
    class Seen { request: any = 0; listening: any = 0; ran: any = 0; }
    const server = new Server();
    const seen = new Seen();
"#;

#[test]
fn literal_emit_only_supplies_its_own_listeners() {
    let pf = facts(&format!(
        r#"{PRELUDE}
        server.on("request", (v: any) => {{ seen.request = v; }});
        server.once("listening", (v: any) => {{ seen.listening = v; seen.ran = new Seen(); }});
        server.emit("listening");
        server.emit("request", new Request());
        server.emit("request", ...[new Request()]);
        console.log(seen.request, seen.listening);
    "#
    ));
    let seen = tmpl(&pf, "Seen");
    let request = &field(seen, "request").kind;
    let listening = &field(seen, "listening").kind;
    assert!(
        !request.top && request.objs.iter().any(|o| o.ends_with(":Request")),
        "{request:?}\n{}",
        pf.dump_text()
    );
    assert!(!listening.top && listening.objs.is_empty(), "{listening:?}");
    let ran = &field(seen, "ran").kind;
    assert!(
        !ran.top && ran.objs.iter().any(|o| o.ends_with(":Seen")),
        "{ran:?}"
    );
}

#[test]
fn computed_registration_and_emit_meet_named_events() {
    let pf = facts(&format!(
        r#"{PRELUDE}
        const key = process.argv[2];
        server.on(key, (v: any) => {{ seen.request = v; }});
        server.prependListener("listening", (v: any) => {{ seen.listening = v; }});
        server.emit("request", new Request());
        server.emit(key, new Seen());
        console.log(seen.request, seen.listening);
    "#
    ));
    let seen = tmpl(&pf, "Seen");
    let request = &field(seen, "request").kind;
    let listening = &field(seen, "listening").kind;
    assert!(
        !request.top && request.objs.iter().any(|o| o.ends_with(":Request")),
        "{request:?}"
    );
    assert!(
        request.objs.iter().any(|o| o.ends_with(":Seen")),
        "{request:?}"
    );
    assert!(
        !listening.top && listening.objs.iter().any(|o| o.ends_with(":Seen")),
        "{listening:?}"
    );
    assert!(
        !listening.objs.iter().any(|o| o.ends_with(":Request")),
        "{listening:?}"
    );
}

#[test]
fn listener_queries_select_the_named_event() {
    let pf = facts(&format!(
        r#"{PRELUDE}
        server.on("request", (v: any) => {{ seen.request = v; }});
        server.on("listening", (v: any) => {{ seen.listening = v; }});
        const request = server.listeners("request")[0];
        const listening = server.rawListeners("listening")[0];
        request(new Request());
        listening(new Seen());
        console.log(seen.request, seen.listening);
    "#
    ));
    let seen = tmpl(&pf, "Seen");
    let request = &field(seen, "request").kind;
    let listening = &field(seen, "listening").kind;
    assert!(
        !request.top && request.objs.iter().any(|o| o.ends_with(":Request")),
        "{request:?}"
    );
    assert!(
        !request.objs.iter().any(|o| o.ends_with(":Seen")),
        "{request:?}"
    );
    assert!(
        !listening.top && listening.objs.iter().any(|o| o.ends_with(":Seen")),
        "{listening:?}"
    );
    assert!(
        !listening.objs.iter().any(|o| o.ends_with(":Request")),
        "{listening:?}"
    );
}
