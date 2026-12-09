//! HOSTINDEX: the indexed and named properties of a legacy platform object
//! (WebIDL §3.9). An interface that declares an indexed property getter
//! (`getter Element? item(unsigned long index)`) or a named property getter
//! (`getter DOMString? getItem(DOMString name)`) makes every instance an
//! exotic object: its [[GetOwnProperty]] (§3.9.1,
//! LegacyPlatformObjectGetOwnProperty) answers an array index from the
//! indexed getter and a supported property name from the named getter, its
//! [[Set]] (§3.9.3) runs the setter of either, its [[Delete]] (§3.9.5) the
//! named deleter, and its [[OwnPropertyKeys]] (§3.9.6) lists the supported
//! indices and names.
//!
//! These are own properties of each instance, never of the interface
//! prototype, so they are declared on `I.instance`, the manifest's object
//! for the own keys of every instance of `I` (`HostObject`); an interface
//! inherits them from its nearest inherited interface that declares them
//! (§3.9: "supports indexed properties" if it or an inherited interface
//! declares the getter), along `I.prototype`'s declared chain.
//!
//! `get` is the value a supported index or name reads, in the operand
//! vocabulary of a member's `returns` (`is(pool(..), Element)`, `prim`,
//! `union`, `fresh`, `slot` from `this`). `set` and `delete` are the
//! setter's and deleter's effects, with the value assigned as `arg 0` and
//! the object as `this`, and the errors they may throw. The two flags are
//! the WebIDL extended attributes that change the named properties'
//! semantics: [LegacyUnenumerableNamedProperties] (the names are not
//! enumerable, §3.9.1 step 2.7) and [LegacyOverrideBuiltIns] (a supported
//! name wins over the prototype chain, §3.9.1 named property visibility).
use super::super::{validate_host_effects, RealmEffect, RealmOperand};
use super::{qualify_effects, HostObject, Index, Scope};
use serde::{Deserialize, Serialize};

/// The indexed properties of an interface's instances.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostIndexed {
    /// The value of a supported index (the indexed property getter's result).
    pub get: RealmOperand,
    /// The indexed property setter; absent: the interface declares none, and
    /// a [[Set]] of an index writes nothing (§3.9.3 then §3.9.2 [[DefineOwnProperty]]
    /// returns false: a TypeError in strict code).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<HostExoticOp>,
}

/// The named properties of an interface's instances.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostNamed {
    /// The value of a supported name (the named property getter's result).
    pub get: RealmOperand,
    /// The named property setter (§3.9.3 step 1.2: it runs for every String
    /// key the instance itself is assigned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<HostExoticOp>,
    /// The named property deleter (§3.9.5 step 2.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete: Option<HostExoticOp>,
    /// [LegacyUnenumerableNamedProperties].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_unenumerable_named_properties: bool,
    /// [LegacyOverrideBuiltIns].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_override_builtins: bool,
}

/// An indexed or named setter or deleter: what it does (`arg 0` the value
/// assigned, `this` the object), and the errors it may throw.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostExoticOp {
    pub effects: Vec<RealmEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub throws: Vec<String>,
}

/// Prefixes the provider's bare names in `o`'s indexed and named
/// declarations (`HostSurface::qualify`).
pub(super) fn qualify(o: &mut HostObject, q: &dyn Fn(&str) -> String) {
    let operand = |op: &mut RealmOperand| {
        let mut fx = [RealmEffect::Returns(std::mem::replace(
            op,
            RealmOperand::Never,
        ))];
        qualify_effects(&mut fx, q);
        let [RealmEffect::Returns(back)] = fx else {
            unreachable!("qualify_effects keeps the effect's kind")
        };
        *op = back;
    };
    let ops = |f: &mut HostExoticOp| {
        qualify_effects(&mut f.effects, q);
        f.throws.iter_mut().for_each(|t| *t = q(t.as_str()));
    };
    if let Some(ix) = &mut o.indexed {
        operand(&mut ix.get);
        ix.set.iter_mut().for_each(ops);
    }
    if let Some(n) = &mut o.named {
        operand(&mut n.get);
        n.set.iter_mut().chain(n.delete.iter_mut()).for_each(ops);
    }
}

/// The checks of `o`'s indexed and named declarations: on an `I.instance`
/// whose [[Prototype]] is `I.prototype`; a getter operand, setter and
/// deleter effects that validate as a member's do; a setter or deleter
/// returns nothing (its result is not observable, §3.9.3, §3.9.5).
pub(super) fn validate(
    o: &HostObject,
    local: &str,
    index: &Index<'_>,
    scope: &Scope<'_>,
    err: &mut dyn FnMut(String),
) {
    if o.indexed.is_none() && o.named.is_none() {
        return;
    }
    let proto = format!("{}.prototype", o.interface);
    if !local.ends_with(".instance") || o.parent.as_deref() != Some(proto.as_str()) {
        err(format!(
            "object {}: indexed and named properties are declared on `I.instance` whose parent is {proto}",
            o.name
        ));
    }
    let names = |n: &str| index.resolves(n);
    let get = |at: String, op: &RealmOperand, err: &mut dyn FnMut(String)| {
        let fx = [RealmEffect::Returns(op.clone())];
        if let Err(e) = validate_host_effects(&at, &fx, &names, scope) {
            err(e);
        }
    };
    let op = |at: String, f: &HostExoticOp, err: &mut dyn FnMut(String)| {
        if f.effects.is_empty() {
            err(format!(
                "{at}: effects is empty; a setter or deleter states its effects, [\"open\"] for unknown code"
            ));
        }
        if f.effects
            .iter()
            .any(|e| matches!(e, RealmEffect::Returns(_)))
        {
            err(format!("{at}: a setter or deleter returns nothing"));
        }
        if let Err(e) = validate_host_effects(&at, &f.effects, &names, scope) {
            err(e);
        }
        for t in &f.throws {
            if !index.resolves(t) {
                err(format!("{at}: throws {t}, which does not resolve"));
            }
        }
    };
    if let Some(ix) = &o.indexed {
        get(format!("{}.<indexed>.get", o.name), &ix.get, err);
        if let Some(f) = &ix.set {
            op(format!("{}.<indexed>.set", o.name), f, err);
        }
    }
    if let Some(n) = &o.named {
        get(format!("{}.<named>.get", o.name), &n.get, err);
        if let Some(f) = &n.set {
            op(format!("{}.<named>.set", o.name), f, err);
        }
        if let Some(f) = &n.delete {
            op(format!("{}.<named>.delete", o.name), f, err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::load_one;

    const FIXTURE: &str = include_str!("../tests/host_surface/valid-native-click.json");

    /// `valid-native-click.json` with `objects` extended by `extra` (JSON
    /// array items, without brackets).
    fn with_objects(extra: &str) -> String {
        let mut v: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let more: serde_json::Value = serde_json::from_str(&format!("[{extra}]")).unwrap();
        let objects = v["objects"].as_array_mut().unwrap();
        objects.extend(more.as_array().unwrap().iter().cloned());
        v.to_string()
    }

    const PROTO: &str = r#"{"name":"HTMLCollection.prototype","interface":"HTMLCollection","parent":"perry-realm:Object.prototype","complete":true,"members":[]}"#;

    fn instance(fields: &str) -> String {
        format!(
            r#"{PROTO},{{"name":"HTMLCollection.instance","interface":"HTMLCollection","parent":"HTMLCollection.prototype","complete":true,"members":[]{fields}}}"#
        )
    }

    #[test]
    fn indexed_and_named_properties_load_qualified() {
        let text = with_objects(&instance(
            r#","indexed":{"get":{"is":{"slot":{"root":{"pool":"nodes"}},"interface":"Element"}}},"named":{"get":{"is":{"slot":{"root":{"pool":"nodes"}},"interface":"Element"}},"set":{"effects":[{"stores":{"src":{"root":{"arg":0}},"dst":{"root":{"pool":"nodes"}}}}],"throws":["perry-realm:TypeError"]},"legacy_unenumerable_named_properties":true}"#,
        ));
        let s = load_one(("t.json", &text)).unwrap();
        let o = s[0]
            .objects
            .iter()
            .find(|o| o.name == "test-dom:HTMLCollection.instance")
            .unwrap();
        let get = format!("{:?}", o.indexed.as_ref().unwrap().get);
        assert!(
            get.contains("test-dom:nodes") && get.contains("test-dom:Element"),
            "{get}"
        );
        let named = o.named.as_ref().unwrap();
        assert!(named.legacy_unenumerable_named_properties);
        assert!(!named.legacy_override_builtins);
        assert_eq!(
            named.set.as_ref().unwrap().throws,
            ["perry-realm:TypeError"]
        );
    }

    #[test]
    fn indexed_and_named_violations_are_load_errors() {
        let get = r#"{"prim":["str"]}"#;
        for (extra, want) in [
            (
                format!(
                    r#"{PROTO},{{"name":"Bad.prototype","interface":"Bad","parent":"perry-realm:Object.prototype","complete":true,"indexed":{{"get":{get}}}}}"#
                ),
                "are declared on `I.instance`",
            ),
            (
                instance(
                    r#","indexed":{"get":{"is":{"slot":{"root":{"pool":"nowhere"}},"interface":"Element"}}}"#,
                ),
                "names nothing the host-surface manifest declares",
            ),
            (
                instance(&format!(
                    r#","named":{{"get":{get},"set":{{"effects":[]}}}}"#
                )),
                "effects is empty",
            ),
            (
                instance(&format!(
                    r#","named":{{"get":{get},"delete":{{"effects":[{{"returns":{get}}}]}}}}"#
                )),
                "a setter or deleter returns nothing",
            ),
            (
                instance(&format!(
                    r#","indexed":{{"get":{get},"set":{{"effects":["open"],"throws":["Nowhere"]}}}}"#
                )),
                "throws test-dom:Nowhere, which does not resolve",
            ),
            (
                instance(&format!(
                    r#","named":{{"get":{get},"legacy_override":true}}"#
                )),
                "unknown field",
            ),
        ] {
            let errors = load_one(("t.json", &with_objects(&extra))).unwrap_err();
            assert!(
                errors.iter().any(|e| e.contains(want)),
                "{want}: {errors:#?}"
            );
        }
    }
}
