//! EE-INIT: `super()` into EventEmitter is node's `EventEmitter.init`
//! (lib/events.js; perry-runtime `init_event_emitter_state_with_presence`):
//! `_events` is a fresh null-prototype object holding the kept listeners
//! (one, or an Array of them) by event name, `_eventsCount` a Number,
//! `_maxListeners` a Number or `undefined`. No unknown value (pino
//! thread-stream `class ThreadStream extends EventEmitter`).
//! `PERRY_FACTS_EEINIT=0`: off (the fields unknown).
use super::*;

const PRE: &str = r#"
    import { EventEmitter } from "events";
    class S extends EventEmitter { constructor() { super(); } }
    class R { v: any; constructor(v: any) { this.v = v; } }
    function onX(v: any): any { return v; }
    const s: any = new S();
    s.on("x", onX);
"#;

fn v(read: &str) -> crate::derive::KindFact {
    let pf = facts(&format!(
        "{PRE}const r = new R({read});\nconsole.log(r.v);\n"
    ));
    field(tmpl(&pf, "R"), "v").kind.clone()
}

#[test]
fn the_bookkeeping_fields_are_known() {
    let c = v("s._eventsCount");
    eprintln!("count {c:?}");
    let num = crate::model::prim::NUM | crate::model::prim::UNDEF;
    assert!(
        !c.top && c.prims & !num == 0 && c.objs.is_empty() && c.funcs == 0,
        "count {c:?}"
    );
    let mx = v("s._maxListeners");
    eprintln!("max {mx:?}");
    assert!(!mx.top && mx.objs.is_empty() && mx.funcs == 0, "max {mx:?}");
    let e = v("s._events");
    eprintln!("events {e:?}");
    assert!(
        !e.top && e.funcs == 0 && e.objs.is_empty() && e.builtin_objs == 1,
        "events {e:?}"
    );
}

#[test]
fn the_events_record_holds_the_kept_listeners() {
    let l = v("s._events.x");
    eprintln!("listener {l:?}");
    assert!(!l.top && l.funcs >= 1, "listener {l:?}");
}
