//! Rule PROTO-SET: a `__proto__` [[Set]] that runs the `%Object.prototype%`
//! setter creates no own property.
//!
//! ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor: a receiver without an own
//! `"__proto__"` looks the key up its chain; where the lookup finds the
//! `%Object.prototype%` accessor (B.2.2.1, `get`/`set __proto__`), the
//! setter runs (B.2.2.1.2: `O.[[SetPrototypeOf]](V)`, `given_prototype`)
//! and no own data property is made. Only an own `"__proto__"` (a
//! definition: `defineProperty`, `JSON.parse`'s CreateDataProperty), a
//! chain ending at `null` before `%Object.prototype%`, an inherited data
//! `"__proto__"`, or a removed or redefined accessor makes the store write
//! an own (enumerable) data property.

use crate::model::*;

impl Model {
    /// The named `__proto__` store into `t` surely runs the
    /// `%Object.prototype%` setter: `t` is a program literal (or a
    /// literal-shaped instance) with no own `"__proto__"` (no definition of
    /// it, `realm_set_open`; no value in its field; no unknown code reaches
    /// it, `is_escaped`), and every prototype it may have (`proto_node`) is
    /// `%Object.prototype%`, a built-in prototype, a literal shape's own
    /// prototype (no member, no parent: OrdinaryObjectCreate with
    /// `%Object.prototype%`, 13.2.5.4), or such a literal in turn, none of
    /// them `null`; nothing deleted or redefined `__proto__` on a built-in
    /// prototype (`reshaped_keys`). Filed by `realm_set_skip`;
    /// `settle_realm_set` re-checks it as the solve grows.
    pub(crate) fn proto_setter_sure(&self, t: Tok, a: Atom) -> bool {
        if self.reshaped_any || self.reshaped_keys.contains(&a) {
            return false;
        }
        let mut seen: Vec<Tok> = Vec::new();
        let mut work = vec![t];
        while let Some(o) = work.pop() {
            if seen.contains(&o) {
                continue;
            }
            seen.push(o);
            match self.toks[o as usize] {
                // The accessor is its own: the lookup stops here.
                TokKind::ObjectProto => continue,
                TokKind::NativeProto(..) => {}
                TokKind::Obj(tm, _) => {
                    if !self.literal_tmpl(tm)
                        || self.is_escaped(o)
                        || self.realm_set_open.contains(&(o, a))
                        || self.held_field(o, a)
                    {
                        return false;
                    }
                }
                TokKind::Proto(tm) => {
                    let tp = &self.tmpls[tm as usize];
                    if !matches!(
                        tp.kind,
                        TmplKind::Class {
                            literal_shape: true,
                            ..
                        }
                    ) || tp.parent.is_some()
                        || tp.native_parent.is_some()
                        || tp.accessor_keys.contains(&a)
                        || tp.proto_members.contains(&a)
                        || self.is_escaped(o)
                        || self.held_field(o, a)
                    {
                        return false;
                    }
                }
                _ => return false,
            }
            if let Some(&pn) = self.proto_node.get(&o) {
                let n = &self.nodes[pn as usize];
                if n.prim != 0 {
                    return false;
                }
                work.extend(n.pts.to_sorted());
            }
        }
        true
    }

    /// An object literal's template, or a literal-shaped class's.
    fn literal_tmpl(&self, tm: TmplId) -> bool {
        match &self.tmpls[tm as usize].kind {
            TmplKind::Lit { .. } => true,
            TmplKind::Class { literal_shape, .. } => *literal_shape,
            _ => false,
        }
    }

    /// Field `a` of `t` holds a value: an own property under `a`.
    fn held_field(&self, t: Tok, a: Atom) -> bool {
        self.fields.get(&(t, a)).is_some_and(|&n| {
            let n = &self.nodes[n as usize];
            n.prim != 0 || !n.pts.is_empty()
        })
    }
}
