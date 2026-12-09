//! Rule HOST-MEMBER-STORE: a program [[Set]] of a declared writable data
//! member of a host-surface prototype (VS Code replaces
//! `HTMLElement.prototype.focus` and calls the saved original through
//! `apply`).
//!
//! ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor: a [[Set]] that finds a
//! writable data property, own or inherited, writes a data property of the
//! receiver (step 2.c-e); the program's later reads of the key on the chain
//! see the stored value (`note_native_data_write`, replayed on the reads),
//! beside the declared one that a read made before the store holds. WebIDL
//! platform algorithms never read the JS-visible member of an interface
//! prototype: they run their internal steps (`focus()` runs the focusing
//! steps, not `this.focus`). A host declaration that reads a property does so
//! through its declared effects (`reads`, `calls` of a `field` slot), which
//! the solve runs as loads that see the stored value too. So no code the
//! solve does not see reads the stored value: the store is no E20 sink.
//!
//! An accessor (its declared setter runs, `chain_setter`), a non-writable
//! member (the [[Set]] writes nothing), an undeclared key, a key the chain
//! finds only on perry's own realm (`Object.prototype.toString`, read by the
//! runtime's ToPrimitive), and perry's intrinsic prototypes (DEC 250's locked
//! families among them) keep the E20 sink.
use crate::model::{Key, Model, Tok, TokKind};

/// Is the named store of `key` onto `t` a write of a declared writable data
/// member of a host-surface prototype that only program code reads?
pub(crate) fn program_member(m: &Model, t: Tok, key: Key) -> bool {
    let Some(h) = super::current() else {
        return false;
    };
    if m.unit_mode || m.foreign_code() {
        return false;
    }
    let (TokKind::NativeProto(base, _), Key::Named(a)) = (&m.toks[t as usize], key) else {
        return false;
    };
    let name = m.atoms[a as usize].as_str();
    if name == "__proto__" || name.starts_with("@@") {
        return false;
    }
    let mut at = h.entry(&format!("{base}.prototype"));
    // A declared chain is short; a cycle is no chain.
    for _ in 0..32 {
        let Some(e) = at else {
            return false;
        };
        if let Some(own) = e.own.iter().find(|o| !o.symbol && o.key == name) {
            return own.writable;
        }
        // Past the host's own declarations (a `perry-realm:` parent) the
        // runtime's realm decides: the E20 sink stays.
        at = e.proto.and_then(|p| h.entry(p));
    }
    false
}
