//! The string methods that read their operands by ECMA-262's algorithm, and
//! the RegExp methods they dispatch to. Each rule is the spec's: which
//! operands are coerced (ToPrimitive), which are called (`GetMethod` of a
//! well-known symbol, with what `this` and arguments), what the callback of
//! `replace` is given, and the result type. A method a program replaced
//! (`intrinsic_miss`) still runs what was stored, beside the rule.

use super::call_effects::site_births::{declared_array, site_part};
use super::collections::cb_call_spread_in;
use super::*;
use crate::builtins::collections::calls::CbArgs;

const WK: &str = collections::WK_PREFIX;

/// ECMA-402 9.2.1 CanonicalizeLocaleList(locales): a string is the one
/// tag; an object is read as array-like: `length` (ToLength), then each
/// element, ToString'd unless an `Intl.Locale` (no program code runs
/// there). Getters run in the loads.
pub(super) fn intl_locales(m: &mut Model, l: NodeId) {
    let len = m.node_l("intl-locales-length");
    let key = Key::Named(m.atom("length"));
    m.cons(
        l,
        Cons::Load {
            key,
            dst: len,
            region: m.thrown,
        },
    );
    to_prim(m, len, "locale list length");
    let e = m.node_l("intl-locales-elem");
    let key = m.elem_key();
    m.cons(
        l,
        Cons::Load {
            key,
            dst: e,
            region: m.thrown,
        },
    );
    to_prim(m, e, "locale list element");
}

/// ECMA-402 9.2.13 GetOption over CoerceOptionsToObject(options): each of
/// `keys` is read (getters run in the loads) and ToString'd or
/// ToBoolean'd; nothing else of the options is read.
pub(super) fn intl_options(m: &mut Model, o: NodeId, keys: &[&str]) {
    for k in keys {
        let v = m.node_l("intl-option");
        let key = Key::Named(m.atom(k));
        m.cons(
            o,
            Cons::Load {
                key,
                dst: v,
                region: m.thrown,
            },
        );
        to_prim(m, v, "Intl option");
    }
}

/// ECMA-402 19.5.1 / 21.1.1 Number.prototype.toLocaleString and
/// BigInt.prototype.toLocaleString(locales, options): InitializeNumberFormat
/// runs CanonicalizeLocaleList on `locales` (`intl_locales`) and reads the
/// NumberFormat option keys of CoerceOptionsToObject(`options`) by Get
/// (`intl_options`); later arguments are not read.
pub(super) fn number_locale_args(m: &mut Model, call: CallId) {
    let c = m.calls[call as usize].clone();
    let ops = positions(m, &c);
    if let Some(&l) = ops.first() {
        intl_locales(m, l);
    }
    if let Some(&o) = ops.get(1) {
        intl_options(m, o, NUMBER_FORMAT_OPTIONS);
    }
}

/// ECMA-402 15.1.2 InitializeNumberFormat with SetNumberFormatDigitOptions
/// and SetNumberFormatUnitOptions: the option keys read from the options
/// object.
const NUMBER_FORMAT_OPTIONS: &[&str] = &[
    "localeMatcher",
    "numberingSystem",
    "style",
    "currency",
    "currencyDisplay",
    "currencySign",
    "unit",
    "unitDisplay",
    "notation",
    "compactDisplay",
    "signDisplay",
    "useGrouping",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
];

/// Every operand of `call` is read by ToPrimitive: its arguments and the
/// elements of each spread (CreateListFromArrayLike / the iteration of
/// `...xs`), read through the element key.
pub(super) fn coerce_operands(m: &mut Model, call: CallId, why: &str) {
    let c = m.calls[call as usize].clone();
    for &a in &c.args {
        to_prim(m, a, why);
    }
    for &sp in &c.spread {
        let e = m.node_l("coerced-spread-elem");
        let key = m.elem_key();
        m.cons(
            sp,
            Cons::Load {
                key,
                dst: e,
                region: m.thrown,
            },
        );
        to_prim(m, e, why);
    }
}

/// Operand `v` is read by ToPrimitive (ToString / ToNumber / ToPropertyKey).
pub(crate) fn to_prim(m: &mut Model, v: NodeId, why: &str) {
    let r = m.reason(&format!("ToPrimitive of the {why}"));
    m.cons(
        v,
        Cons::Implicit {
            reason: r,
            proto: Protocol::ToPrimitive,
            region: m.thrown,
        },
    );
}

/// `Get(recv, key)`: a getter runs; the value is read as a primitive.
pub(crate) fn read_prim(m: &mut Model, recv: NodeId, key: &str, why: &str) {
    let a = m.atom(key);
    let dst = m.node_l("read");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(a),
            dst,
            region: m.thrown,
        },
    );
    to_prim(m, dst, why);
}

/// `String.raw(template, ...substitutions)` (ECMA-262 22.1.2.4): ToObject
/// of the template, Get `raw` and ToObject of it, LengthOfArrayLike (Get
/// `length`, ToLength: ToPrimitive, 7.1.20), Get of each index and ToString
/// of it (7.1.17: ToPrimitive), ToString of each substitution. No other key
/// is read, no read value is called or handed on; the result is a String.
/// One rule for a call of the builtin and the lowered `Expr::StringRaw`.
pub(crate) fn string_raw(m: &mut Model, template: NodeId, substitutions: NodeId) {
    let ra = m.atom("raw");
    let raw = m.node_l("String.raw-raw");
    m.cons(
        template,
        Cons::Load {
            key: Key::Named(ra),
            dst: raw,
            region: m.thrown,
        },
    );
    read_prim(m, raw, "length", "String.raw segments length ToLength");
    let i = m.node_l("String.raw-index");
    m.add_prim(i, prim::NUM);
    let seg = m.node_l("String.raw-segment");
    m.cons(
        raw,
        Cons::IdxLoad {
            idx: i,
            dst: seg,
            shape: 0,
            enumerable: false,
            kept: false,
            conv: false,
            region: m.thrown,
        },
    );
    to_prim(m, seg, "String.raw segment ToString");
    to_prim(m, substitutions, "String.raw substitution ToString");
}

/// `Get(recv, key)` whose value is only tested (IsRegExp reads `@@match`).
pub(crate) fn read_only(m: &mut Model, recv: NodeId, key: &str) {
    let a = m.atom(key);
    let dst = m.node_l("read");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(a),
            dst,
            region: m.thrown,
        },
    );
}

/// A call the builtin makes while it runs: `recv[key](...args)`.
#[track_caller]
fn method_call(m: &mut Model, by: CallId, recv: NodeId, key: &str, args: Vec<NodeId>) -> NodeId {
    let a = m.atom(key);
    let ret = m.node_l("builtin-ret");
    m.set_native_frame(ret, m.call_run(by));
    let call = m.calls.len() as CallId;
    let _call = m.chain_call(
        by,
        0,
        recv,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(recv),
            args,
            spread: vec![],
            ret,
            site: call,
            region: m.calls[by as usize].region,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, call| {
            m.cons(
                tg,
                Cons::MCall {
                    key: Key::Named(a),
                    call,
                },
            )
        },
    );
    ret
}

fn sym_call(m: &mut Model, by: CallId, recv: NodeId, sym: &str, args: Vec<NodeId>) -> NodeId {
    method_call(m, by, recv, &format!("{WK}{sym}"), args)
}

pub(super) fn str_node(m: &mut Model) -> NodeId {
    let n = m.node_l("str");
    m.add_prim(n, prim::STR);
    n
}

/// What the callback of `replace` is given (22.2.6.11 step 14, 22.1.3.19.1):
/// the match, the captures (strings or undefined), the offset, the string,
/// and, after a regexp match, namedCaptures when it is not undefined (step
/// 14.k): `groups`, what the match record holds under "groups" (rule
/// GROUPS-ARG; a String search passes no groups, 22.1.3.19 step 6.b).
fn replacer_arg(m: &mut Model, by: CallId, groups: Option<NodeId>) -> NodeId {
    let n = m.node_l("replacer-arg");
    m.add_prim(n, prim::STR | prim::NUM | prim::UNDEF);
    if m.groups_arg_sabotage {
        let g = site_tmpl(m, by, "groups");
        let fa = m.field_any(g);
        m.add_prim(fa, prim::STR | prim::UNDEF);
        m.add_tok(n, g);
    } else if let Some(g) = groups {
        m.edge(g, n);
    }
    n
}

/// `replaceValue`: called (undefined this) when callable, with its result
/// ToString'd; otherwise ToString'd itself.
fn replace_value(m: &mut Model, by: CallId, rv: NodeId, groups: Option<NodeId>, list: ArgList) {
    to_prim(m, rv, "replaceValue ToString");

    // String search passes (matched, position, string). A RegExp search
    // passes (matched, ...captures, position, S, namedCaptures?) (22.2.6.11
    // steps 14.i-14.k): the pattern decides how many, so five joined
    // positions are followed by a list of any length of the same values.
    let (args, spread) = match list {
        ArgList::Complete => {
            let text = str_node(m);
            let pos = m.prim_src(prim::NUM, "replace-position");
            (vec![text, pos, text], vec![])
        }
        _ => {
            let a = replacer_arg(m, by, groups);
            let more = collections::iter_over(m, by, "ReplacerArgs", a);
            let tail = m.node_l("replacer-args");
            m.add_tok(tail, more);
            (vec![a; 5], vec![tail])
        }
    };
    let region = m.calls[by as usize].region;
    let r = cb_call_spread_in(
        m,
        by,
        rv,
        CbArgs {
            this: ThisArg::Undef,
            args,
            arg_list: list,
            spread,
        },
        region,
        None,
    );
    to_prim(m, r, "replace callback result ToString");
}

/// What `RegExp.prototype[@@x]` does with the match record `exec` returned
/// (22.2.6.11 / 22.2.6.8, GetSubstitution 22.1.3.19.1): it reads the
/// record's `length`, its captures (index keys), `index` and `groups`, and
/// the properties of the groups object under the template's group names,
/// each ToString'd or ToNumber'd. No other key of the record and no
/// property of a capture or of `index` is read.
fn read_match(m: &mut Model, rec: NodeId) -> NodeId {
    read_prim(m, rec, "length", "match record length ToLength");
    read_prim(m, rec, "index", "match record index ToIntegerOrInfinity");
    let cap = m.node_l("match-capture");
    let i = m.node_l("match-capture-index");
    m.add_prim(i, prim::NUM);
    m.cons(
        rec,
        Cons::IdxLoad {
            idx: i,
            dst: cap,
            shape: 0,
            enumerable: false,
            kept: false,
            conv: false,
            region: m.thrown,
        },
    );
    to_prim(m, cap, "match record capture ToString");
    let ga = m.atom("groups");
    let groups = m.node_l("match-groups");
    m.cons(
        rec,
        Cons::Load {
            key: Key::Named(ga),
            dst: groups,
            region: m.thrown,
        },
    );
    let g = m.node_l("match-group");
    m.cons(
        groups,
        Cons::Load {
            key: Key::any(),
            dst: g,
            region: m.thrown,
        },
    );
    to_prim(m, g, "match record group ToString");
    groups
}

/// A string method of a primitive receiver, by its algorithm. `false`: no
/// rule (the method keeps the generic summary).
/// The operand of each argument position a positional member reads (at
/// most three: replace, split, localeCompare). Without a spread they are
/// the arguments. With one, an argument may be shifted to a later position
/// by the spreads before it, and a spread element (its element key: the
/// iteration of `...xs`, CreateListFromArrayLike of `apply`) may land in
/// any position: position `i` reads the arguments up to `i` and every
/// spread element, and each position runs its own operand model.
fn positions(m: &mut Model, c: &CallSite) -> Vec<NodeId> {
    if c.spread.is_empty() {
        return c.args.clone();
    }
    let elems: Vec<NodeId> = c
        .spread
        .iter()
        .map(|&sp| {
            let e = m.node_l("spread-operand");
            let key = m.elem_key();
            m.cons(
                sp,
                Cons::Load {
                    key,
                    dst: e,
                    region: m.thrown,
                },
            );
            e
        })
        .collect();
    (0..3)
        .map(|i| {
            let n = m.node_l("positional-operand");
            for &a in c.args.iter().take(i + 1).chain(&elems) {
                m.edge(a, n);
            }
            n
        })
        .collect()
}

fn generated_string_result(m: &mut Model, call: CallId) {
    let dst = m.calls[call as usize].ret;
    m.add_s(dst, &[], prim::STR, STRS_ALL);
}

/// Rule R-HTML-WRAP: the result of `op` on the primitive String receiver
/// follows the receiver's entries (`Cons::TextOp`). `ToString(this)` of
/// another receiver is no entry of the `this` node: a CreateHTML result
/// still starts with its opening tag, any other one is any String.
fn text_result(m: &mut Model, call: CallId, op: TextOp) {
    let c = m.calls[call as usize].clone();
    let attr = op.html().is_some_and(|(_, a)| !a.is_empty());
    let converted = m.this_converted && m.text_sabotage != Some("textthis");
    match c.this {
        // A spread may pass no attribute value at all.
        ThisArg::Node(recv) if !converted && !(attr && !c.spread.is_empty()) => {
            let arg = match attr {
                true => c.args.first().copied().unwrap_or(NO_NODE),
                false => NO_NODE,
            };
            let k = Cons::TextOp {
                dst: c.ret,
                recv,
                arg,
                op,
            };
            m.cons(recv, k);
            if arg != NO_NODE {
                m.cons(arg, k);
            }
        }
        _ => {
            let strs = m.html_open_strs(op);
            m.add_s(c.ret, &[], prim::STR, strs);
        }
    }
}

pub(super) fn string_method(m: &mut Model, call: CallId, name: &str) -> bool {
    let c = m.calls[call as usize].clone();
    // The members that read no operand, or only coerce every operand: the
    // positions do not matter, so a spread call (`apply`, `f(...xs)`) is
    // the same rule over the spread's elements.
    match name {
        // 22.1.3.28 / .30 / .10 / .31: no operand is read.
        // 22.1.3.32 / .33 / .34 TrimString(this, where) reads no operand;
        // B.2.2.15 / .16: `trimLeft` / `trimRight` are `trimStart` /
        // `trimEnd`. B.2.2.3-.14 CreateHTML without an attribute (`big`,
        // `blink`, ... `sup`) reads no operand either.
        // Rule K7: the case maps keep the infix entries of a String-only
        // receiver (`Cons::CaseMap`).
        "toLowerCase" | "toUpperCase" if matches!(c.this, ThisArg::Node(_)) => {
            if let ThisArg::Node(r) = c.this {
                let upper = name == "toUpperCase";
                m.cons(r, Cons::CaseMap { dst: c.ret, upper });
            }
            return true;
        }
        "toLowerCase" | "toUpperCase" | "toWellFormed" => {
            generated_string_result(m, call);
            return true;
        }
        "trim" | "trimStart" | "trimEnd" | "trimLeft" | "trimRight" | "big" | "blink" | "bold"
        | "fixed" | "italics" | "small" | "strike" | "sub" | "sup" => {
            text_result(m, call, TextOp::of(name).expect("a text method"));
            return true;
        }
        // B.2.2.2 CreateHTML with an attribute (`anchor` name, `fontcolor`
        // color, `fontsize` size, `link` url): only the first argument is
        // read, ToString'd.
        "anchor" | "fontcolor" | "fontsize" | "link" => {
            if let Some(&v) = positions(m, &c).first() {
                to_prim(m, v, "CreateHTML attribute value ToString");
            }
            text_result(m, call, TextOp::of(name).expect("a text method"));
            return true;
        }
        "isWellFormed" => {
            ret_prim(m, call, prim::BOOL);
            return true;
        }
        // Rules KEY2a / KEY2b (22.1.3.9 / 22.1.3.12 with no position,
        // 22.1.3.25): on a receiver node the solve folds the constants
        // (`Cons::StrIndex`, `Cons::StrSubstring`); any Number / String
        // when they are not constants.
        "indexOf" | "lastIndexOf" | "substring"
            if matches!(c.this, ThisArg::Node(_))
                && c.spread.is_empty()
                && (name == "substring" || c.args.len() == 1) =>
        {
            coerce_operands(m, call, "string method operand");
            m.zs_absorbing = true;
            let ThisArg::Node(recv) = c.this else {
                unreachable!()
            };
            let a0 = c.args.first().copied().unwrap_or(NO_NODE);
            let a1 = c.args.get(1).copied().unwrap_or(NO_NODE);
            let k = match name {
                "substring" => Cons::StrSubstring {
                    dst: c.ret,
                    recv,
                    start: a0,
                    end: a1,
                },
                _ => Cons::StrIndex {
                    dst: c.ret,
                    recv,
                    search: a0,
                    last: name == "lastIndexOf",
                },
            };
            for x in [recv, a0, a1] {
                if x != NO_NODE {
                    m.cons(x, k);
                }
            }
            return true;
        }
        // Every operand is ToString'd or ToIntegerOrInfinity'd.
        "charAt" | "charCodeAt" | "codePointAt" | "at" | "slice" | "substring" | "substr"
        | "padStart" | "padEnd" | "repeat" | "concat" | "normalize" | "indexOf" | "lastIndexOf"
        | "toFixed" | "toPrecision" | "toExponential" => {
            coerce_operands(m, call, "string method operand");
            // −0 tolerance (`Model::with_native`): ToString and
            // ToIntegerOrInfinity give `-0` and `0` the same result.
            m.zs_absorbing = true;
            let r = match name {
                "at" => prim::STR | prim::UNDEF,
                "charCodeAt" | "indexOf" | "lastIndexOf" => prim::NUM,
                "codePointAt" => prim::NUM | prim::UNDEF,
                _ => prim::STR,
            };
            // `charAt` and `at` read one code unit (or none: `""`,
            // `undefined`); `"lit".indexOf(..)` is in `[-1, len]` (PR D,
            // `Model::str_index_len`).
            let one_unit = matches!(name, "charAt" | "at");
            let index_len = m
                .str_index_len
                .get(&call)
                .copied()
                .filter(|_| matches!(name, "indexOf" | "lastIndexOf"));
            // Rule CU: a code unit at a text-proven index (`Model::code_unit_calls`).
            let code_unit = name == "charCodeAt" && m.code_unit_calls.contains(&call);
            let saved = (one_unit || index_len.is_some() || code_unit).then(|| {
                let num = match index_len {
                    Some(l) => crate::model::Iv::int(-1, l),
                    None if code_unit => crate::model::Iv::int(0, 65535),
                    None => crate::model::Iv::TOP,
                };
                m.cur_range.replace(crate::model::Rg {
                    num,
                    chr: crate::model::range::CHAR_ANY,
                    frac: index_len.is_none() && !code_unit,
                })
            });
            if name == "normalize" {
                text_result(m, call, TextOp::Normalize);
            } else if r == prim::STR && !one_unit {
                generated_string_result(m, call);
            } else {
                ret_prim(m, call, r);
            }
            if let Some(saved) = saved {
                m.cur_range = saved;
            }
            return true;
        }
        // 22.1.3.36: no operand is read; a String Iterator over the code
        // points (strings), whose [[Prototype]] is
        // `%StringIteratorPrototype%` (CreateIteratorFromClosure).
        n if n == collections::WK_ITERATOR => {
            let cps = m.node_l("string-iterator-values");
            m.add_prim(cps, prim::STR);
            let it = collections::iter_over(m, call, members::STRING_ITERATOR, cps);
            ret_tok(m, call, it);
            return true;
        }
        _ => {}
    }
    let ops = positions(m, &c);
    let arg0 = ops.first().copied();
    let s = str_node(m);
    match name {
        // 22.1.3.19 / .20: GetMethod(searchValue, @@replace) called with
        // (O, replaceValue); else the search string, ToString'd, and
        // replaceValue called with (match, position, string). replaceAll
        // first tests IsRegExp(searchValue) and reads its `flags`.
        "replace" | "replaceAll" => {
            let (Some(p), Some(rv)) = (arg0, ops.get(1).copied()) else {
                for &a in &ops {
                    to_prim(m, a, "String.prototype.replace operand");
                }
                generated_string_result(m, call);
                return true;
            };
            to_prim(m, p, "replace searchValue ToString");
            if name == "replaceAll" {
                read_only(m, p, &format!("{WK}match"));
                read_prim(m, p, "flags", "replaceAll flags ToString");
            }
            replace_value(m, call, rv, None, ArgList::Complete);
            let r = sym_call(m, call, p, "replace", vec![s, rv]);
            m.edge(r, c.ret);
            // Rule M6: a String result, one constant when the three
            // operands are constants (`Cons::StrReplace`).
            match c.this {
                ThisArg::Node(recv) if name == "replace" => {
                    // Rule REPLACE-RECV: a converted receiver is no entry
                    // of the `this` node.
                    let direct = !m.this_converted || m.replace_sabotage == Some("replrecv");
                    let k = Cons::StrReplace {
                        dst: c.ret,
                        recv,
                        search: p,
                        repl: rv,
                        direct,
                    };
                    for x in [recv, p, rv] {
                        m.cons(x, k);
                    }
                }
                _ => generated_string_result(m, call),
            }
            true
        }
        // 22.1.3.23: GetMethod(separator, @@split) called with (O, limit);
        // else ToString(separator), ToUint32(limit).
        "split" => {
            if let Some(p) = arg0 {
                let lim = ops.get(1).copied().unwrap_or(s);
                // Steps 4-5 run only when GetMethod(separator, @@split)
                // is undefined or null (a nullish separator skips step 2):
                // the separator and limit are converted behind a nullish
                // test of the same lookup the call below makes.
                let wk = m.atom(&format!("{WK}split"));
                let g = m.node_l("split @@split");
                m.cons(
                    p,
                    Cons::Load {
                        key: Key::Named(wk),
                        dst: g,
                        region: m.thrown,
                    },
                );
                let conv = m.node_l("split separator");
                let conv_lim = m.node_l("split limit");
                for (test_on, from, dst) in [(g, p, conv), (g, lim, conv_lim), (p, lim, conv_lim)] {
                    m.cons(
                        test_on,
                        Cons::Guard {
                            test: crate::model::guard::NULLISH,
                            from,
                            dst,
                        },
                    );
                }
                to_prim(m, conv, "split separator ToString");
                to_prim(m, conv_lim, "split limit ToUint32");
                let r = sym_call(m, call, p, "split", vec![s, lim]);
                m.edge(r, c.ret);
            }
            let a = site_tmpl(m, call, "Array");
            let fa = m.field_any(a);
            // Rule R-SPLIT-CONST: the pieces of constants
            // (`Cons::StrSplit`); else any String.
            match c.this {
                ThisArg::Node(recv) if ops.len() <= 2 => {
                    let sep = arg0.unwrap_or(NO_NODE);
                    let k = Cons::StrSplit { dst: fa, recv, sep };
                    m.cons(recv, k);
                    if sep != NO_NODE {
                        m.cons(sep, k);
                    }
                }
                _ => m.add_prim(fa, prim::STR),
            }
            ret_tok(m, call, a);
            true
        }
        // 22.1.3.13 / .14 / .22: GetMethod(regexp, @@match / @@matchAll /
        // @@search) called with (O), else RegExpCreate(regexp):
        // ToString(regexp) (`regexp_create`). matchAll first tests IsRegExp
        // and reads `flags`. The result is what one of the two calls
        // returns, and nothing else.
        "match" | "matchAll" | "search" => {
            if let Some(p) = arg0 {
                to_prim(m, p, "RegExpCreate pattern ToString");
                if name == "matchAll" {
                    read_only(m, p, &format!("{WK}match"));
                    read_prim(m, p, "flags", "matchAll flags ToString");
                }
                let r = sym_call(m, call, p, name, vec![s]);
                m.edge(r, c.ret);
            }
            if str_regexp_create_on() {
                regexp_create(m, call, arg0, name, s, c.ret);
            } else {
                ret_undescribed(m, call);
            }
            true
        }
        // 22.1.3.7 / .24 / .8 step 2: IsRegExp(searchString) reads @@match;
        // then ToString.
        "includes" | "startsWith" | "endsWith" => {
            if let Some(p) = arg0 {
                read_only(m, p, &format!("{WK}match"));
            }
            // searchString and position; later arguments are not read.
            for &a in ops.iter().take(2) {
                to_prim(m, a, "string search operand");
            }
            ret_prim(m, call, prim::BOOL);
            true
        }
        // 22.1.3.12 / .26 / .27 with ECMA-402 19.1.2 / 19.1.3 / 19.1.4:
        // `that` is ToString'd; `locales` is CanonicalizeLocaleList'd
        // (`intl_locales`); localeCompare's `options` is read by
        // InitializeCollator's GetOption calls (`intl_options`). Later
        // arguments are not read.
        "localeCompare" | "toLocaleLowerCase" | "toLocaleUpperCase" => {
            let compare = name == "localeCompare";
            if compare && let Some(t) = arg0 {
                to_prim(m, t, "localeCompare operand");
            }
            if let Some(&l) = ops.get(compare as usize) {
                intl_locales(m, l);
            }
            if let (true, Some(&o)) = (compare, ops.get(2)) {
                intl_options(
                    m,
                    o,
                    &[
                        "usage",
                        "localeMatcher",
                        "collation",
                        "numeric",
                        "caseFirst",
                        "sensitivity",
                        "ignorePunctuation",
                    ],
                );
            }
            if name == "localeCompare" {
                ret_prim(m, call, prim::NUM);
            } else {
                generated_string_result(m, call);
            }
            true
        }
        _ => false,
    }
}

/// Rule STR-REGEXP-CREATE (ECMA-262 22.1.3.13 steps 3-5, 22.1.3.14 steps
/// 3-6, 22.1.3.22 steps 3-5; perry-runtime regex/perex_match_search.rs
/// `string`): where `GetMethod(regexp, @@sym)` is undefined or null, or
/// `regexp` is (or is not given), the method creates a RegExp
/// (RegExpCreate: an intrinsic RegExp born at `call`, its pattern
/// ToString(regexp), flags "" or "g") and returns `Invoke(rx, @@sym, «S»)`.
/// The new RegExp reaches that call where `regexp` may be a primitive, or
/// behind the nullish test of the same lookup the call on `regexp` makes,
/// as `split`'s conversion does.
fn regexp_create(
    m: &mut Model,
    call: CallId,
    p: Option<NodeId>,
    name: &str,
    s: NodeId,
    ret: NodeId,
) {
    let rx = site_tmpl(m, call, "RegExp");
    let born = m.node_l("RegExpCreate");
    m.add_tok(born, rx);
    let recv = match p {
        None => born,
        Some(p) => {
            let wk = m.atom(&format!("{WK}{name}"));
            let g = m.node_l("RegExpCreate GetMethod");
            m.cons(
                p,
                Cons::Load {
                    key: Key::Named(wk),
                    dst: g,
                    region: m.thrown,
                },
            );
            // The runtime looks the method up on an object only
            // (`semantic_object`): every primitive `regexp`, nullish or
            // not, creates the RegExp; an object does where its lookup
            // gives undefined or null.
            use crate::model::guard::{BOXED_BOOL, BOXED_NUM, BOXED_OTHER, BOXED_STR, NULLISH};
            let recv = m.node_l("RegExpCreate receiver");
            let tests = [
                (g, NULLISH),
                (p, NULLISH),
                (p, BOXED_STR),
                (p, BOXED_NUM),
                (p, BOXED_BOOL),
                (p, BOXED_OTHER),
            ];
            for (test_on, test) in tests {
                m.cons(
                    test_on,
                    Cons::Guard {
                        test,
                        from: born,
                        dst: recv,
                    },
                );
            }
            recv
        }
    };
    let r = sym_call(m, call, recv, name, vec![s]);
    m.edge(r, ret);
}

/// `PERRY_FACTS_STRRX=0`: rule STR-REGEXP-CREATE off (`string_method`).
fn str_regexp_create_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_STRRX").as_deref() != Ok("0"))
}

/// The methods of a RegExp object this module describes.
pub(super) fn regexp_described(name: &str) -> bool {
    matches!(
        name,
        "exec"
            | "test"
            | "@@__perry_wk_replace"
            | "@@__perry_wk_match"
            | "@@__perry_wk_search"
            | "@@__perry_wk_split"
    ) || (name == "@@__perry_wk_matchAll" && rx_match_all_on())
}

/// `PERRY_FACTS_RXMATCHALL=0`: rule RXMATCHALL off (`regexp_described`).
fn rx_match_all_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_RXMATCHALL").as_deref() != Ok("0"))
}

/// `indices` of the `exec` record `rec` of regexp `t` (22.2.7.2 steps 34-35,
/// 22.2.7.8 MakeMatchIndicesIndexPairArray): an Array with an element for
/// each group from 0, a pair Array of the capture's start and end
/// (22.2.7.7 GetMatchIndexPair) or `undefined` for a group that took no part,
/// and `groups`: `undefined`, or, when the pattern names a group, an object
/// without a prototype that holds the same pairs under the names.
fn match_indices(m: &mut Model, t: Tok, rec: Tok, call: CallId) {
    const RULE: &str = "MakeMatchIndicesIndexPairArray";
    if m.match_indices_sabotage {
        return;
    }
    let pair = declared_array(m, call, RULE, 0, 2);
    let ends = m.field_any(pair);
    m.add_prim(ends, prim::NUM);
    let indices = site_part(m, call, "Array", true, (RULE, 1));
    let elems = m.field_any(indices);
    m.add_tok(elems, pair);
    m.add_prim(elems, prim::UNDEF);
    let ga = m.atom("groups");
    let gf = m.field(indices, ga);
    m.add_prim(gf, prim::UNDEF);
    if m.regexp_may_name_groups(t) {
        let g = site_part(m, call, "groups", false, (RULE, 2));
        let named = m.field_any(g);
        m.add_tok(named, pair);
        m.add_prim(named, prim::UNDEF);
        m.add_tok(gf, g);
    }
    let ia = m.atom("indices");
    let f = m.field(rec, ia);
    m.add_tok(f, indices);
    // A regexp of unknown flags may leave it out.
    m.add_prim(f, prim::UNDEF);
}

/// Rule RT (`regex_tail`): the record `rec` of `exec` on receiver `t`
/// holds group k and the tail's groups in index slots (`index_slot`) the
/// input's suffixes derive (`Cons::Captures`). A receiver of no analysable
/// literal, a second tail at the same record or no input: every index may
/// hold any capture (`index_slots_merge`).
fn exec_captures(m: &mut Model, t: Tok, rec: Tok, input: Option<NodeId>) {
    let pat = match m.toks[t as usize] {
        TokKind::Obj(tm, _) => m.regexp_tail_of.get(&tm).copied(),
        _ => None,
    };
    // Rule M7: an object of `new RegExp(P)`: P's tail once P is decided;
    // while it is not, the record waits for it (`Model::regexp_pattern`)
    // and a read of a constant index reads that index's slot
    // (`exact_index_slot`).
    if let (None, Some(s)) = (pat, input)
        && m.regexp_ctor_toks.contains(&t)
    {
        match m.regexp_ctor_pat.get(&t).copied() {
            None => {
                m.regexp_pending.entry(t).or_default().push((rec, s));
                m.regexp_pending_recs.insert(rec);
            }
            Some((_, p)) => m.exec_attach(t, rec, p, s),
        }
        return;
    }
    let (Some(pat), Some(s)) = (pat, input) else {
        m.index_slots_merge(rec);
        return;
    };
    m.exec_attach_tail(rec, pat, s);
}

/// `RegExp.prototype` methods (22.2.6). Each runs the object's `exec`
/// through a property lookup (RegExpExec), so a replaced or overridden
/// `exec` is called; the builtin `exec` reads `lastIndex` and ToString's
/// its argument. `@@split` constructs its splitter through the species
/// constructor and runs that splitter's `exec`; `@@matchAll` keeps the
/// generic summary.
/// What `RegExp.prototype[@@replace]` reads of the regex besides its
/// match state (22.2.6.11 steps 5-8 `flags`, 22.2.7.1 RegExpExec `exec`;
/// 22.2.6.4 the `flags` getter reads the flag accessors).
pub(crate) const REGEXP_REPLACE_READS: [&str; 10] = [
    "exec",
    "flags",
    "global",
    "hasIndices",
    "ignoreCase",
    "multiline",
    "dotAll",
    "unicode",
    "unicodeSets",
    "sticky",
];

pub(super) fn regexp_method(m: &mut Model, t: Tok, name: &str, call: CallId) {
    let c = m.calls[call as usize].clone();
    let recv = m.node_l("regexp");
    m.add_tok(recv, t);
    if let Some(s) = c.arg(0).copied() {
        to_prim(m, s, "RegExp argument ToString");
    }
    match name {
        "exec" => {
            read_prim(m, recv, "lastIndex", "RegExp lastIndex ToLength");
        }
        "@@__perry_wk_split" => {
            split(m, call, recv);
            return;
        }
        "@@__perry_wk_matchAll" => {
            match_all(m, call, recv);
            return;
        }
        // 22.2.6.16 RegExp.prototype.test: ToString(S) (above), then
        // RegExpExec(R, string) (22.2.7.1: Get `exec` and call it, else
        // RegExpBuiltinExec), and the match compared with null. It reads no
        // `flags` and no key of the match, so no getter of either runs.
        "test" => {
            if let Some(s) = c.arg(0).copied() {
                method_call(m, call, recv, "exec", vec![s]);
            }
        }
        _ => {
            let mut groups = None;
            if let Some(s) = c.arg(0).copied() {
                read_prim(m, recv, "flags", "RegExp flags ToString");
                let r = method_call(m, call, recv, "exec", vec![s]);
                groups = Some(read_match(m, r));
                if name == "@@__perry_wk_match" {
                    m.edge(r, c.ret);
                }
            }
            if name == "@@__perry_wk_replace"
                && let Some(&rv) = c.arg(1)
            {
                replace_value(m, call, rv, groups, ArgList::Projected);
                // Rule M9 (`Model::class_replace_strs`): every value the
                // result depends on runs it again.
                let k = Cons::ClassReplace {
                    dst: c.ret,
                    tok: t,
                    repl: rv,
                };
                let mut on = vec![rv];
                if let Some(&(p, f)) = m.regexp_ctor_args.get(&t) {
                    on.extend([p, f]);
                }
                for key in REGEXP_REPLACE_READS {
                    let a = m.atom(key);
                    on.push(m.field(t, a));
                }
                for x in on {
                    m.cons(x, k);
                }
                return;
            }
        }
    }
    // 22.2.6.16 test: a Boolean; 22.2.6.11 @@replace: the accumulated
    // String; 22.2.6.12 @@search: the match index.
    match name {
        "test" => ret_prim(m, call, prim::BOOL),
        "@@__perry_wk_replace" => ret_prim(m, call, prim::STR),
        "@@__perry_wk_search" => ret_prim(m, call, prim::NUM),
        // 22.2.7.2 RegExpBuiltinExec: null, or an Array of the match and
        // the captures (String or undefined) with `index`, `input` and
        // `groups` (an object of String or undefined, or undefined).
        "exec" => {
            // Born hole-free: steps 22 and 33 define every index 0 ..= the
            // group count (`Model::exec_index_present`).
            let rec = site_tmpl_born(m, call, "Array", true, false);
            let fa = m.field_any(rec);
            m.add_prim(fa, prim::STR | prim::UNDEF);
            for (key, p) in [
                ("index", prim::NUM),
                ("input", prim::STR),
                ("groups", prim::UNDEF),
            ] {
                let a = m.atom(key);
                let f = m.field(rec, a);
                m.add_prim(f, p);
            }
            // Rule GROUPS-ARG: a groups object only when the pattern may
            // declare a group name (22.2.7.2 steps 33-34); else undefined.
            if m.regexp_may_name_groups(t) {
                let g = site_tmpl(m, call, "groups");
                let gf = m.field_any(g);
                m.add_prim(gf, prim::STR | prim::UNDEF);
                let a = m.atom("groups");
                let f = m.field(rec, a);
                m.add_tok(f, g);
            }
            if m.regexp_may_have_indices(t) {
                match_indices(m, t, rec, call);
            }
            exec_captures(m, t, rec, c.arg(0).copied());
            ret_tok(m, call, rec);
            ret_prim(m, call, prim::NULL);
        }
        // 22.2.6.8 @@match: not global, what RegExpExec returned (an edge
        // from that call, above); global, null or an Array of the matched
        // Strings.
        "@@__perry_wk_match" => {
            let a = site_tmpl(m, call, "Array");
            let fa = m.field_any(a);
            m.add_prim(fa, prim::STR);
            ret_tok(m, call, a);
            ret_prim(m, call, prim::NULL);
        }
        _ => ret_undescribed(m, call),
    }
}

/// 22.2.6.14 `RegExp.prototype[@@split]`: the splitter is constructed by
/// the species constructor (the receiver's `constructor` and its
/// `@@species`, or `%RegExp%`), its `lastIndex` is Set and its `exec` run
/// through the property lookup; the result is an ArrayCreate'd Array of the
/// substrings (String) and of the captures `Get(z, i)` of what `exec`
/// returned. While the constructor is `%RegExp%` and `exec` the intrinsic,
/// the captures are String or undefined; a program constructor or `exec`
/// is code the solve runs, and what it returns is a capture.
fn split(m: &mut Model, call: CallId, recv: NodeId) {
    let c = m.calls[call as usize].clone();
    read_prim(m, recv, "flags", "RegExp flags ToString");
    let k = m.atom("constructor");
    let cn = m.node_l("species-constructor");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
            region: m.thrown,
        },
    );
    // SpeciesConstructor: `constructor` undefined or a species of
    // undefined/null is `%RegExp%`.
    let sc = m.node_l("species");
    let rx = m.tok(TokKind::Builtin(BuiltinNs::RegExp));
    m.add_tok(sc, rx);
    let sp = m.atom(&format!("{WK}species"));
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sp),
            dst: sc,
            region: m.thrown,
        },
    );
    let fl = str_node(m);
    let splitter = construct(m, call, sc, vec![recv, fl]);
    if let Some(&lim) = c.arg(1) {
        to_prim(m, lim, "@@split limit ToUint32");
    }
    let Some(&s) = c.arg(0) else {
        let a = site_tmpl(m, call, "Array");
        ret_tok(m, call, a);
        return;
    };
    // Set(splitter, "lastIndex", q, true), then RegExpExec(splitter, S).
    let li = m.atom("lastIndex");
    let q = m.node_l("split-lastIndex");
    m.add_prim(q, prim::NUM);
    let site = m.anon_post_site("RegExp.prototype[@@split] lastIndex");
    m.cons(
        splitter,
        Cons::Store {
            key: Key::Named(li),
            src: q,
            site,
            region: m.thrown,
        },
    );
    let z = method_call(m, call, splitter, "exec", vec![s]);
    read_prim(m, splitter, "lastIndex", "@@split lastIndex ToLength");
    read_prim(m, z, "length", "@@split captures LengthOfArrayLike");
    let cap = m.node_l("split-capture");
    let i = m.node_l("split-capture-index");
    m.add_prim(i, prim::NUM);
    m.cons(
        z,
        Cons::IdxLoad {
            idx: i,
            dst: cap,
            shape: 0,
            enumerable: false,
            kept: false,
            conv: false,
            region: m.thrown,
        },
    );
    let a = site_tmpl(m, call, "Array");
    let fa = m.field_any(a);
    m.add_prim(fa, prim::STR);
    m.edge(cap, fa);
    ret_tok(m, call, a);
}

/// Rule RXMATCHALL: 22.2.6.9 `RegExp.prototype[@@matchAll]` (perry-runtime
/// regex/match_all.rs `regexp_owned`). The matcher is constructed by the
/// species constructor (the receiver's `constructor` and its `@@species`,
/// or `%RegExp%`) from the receiver and its ToString'd `flags`; the
/// receiver's `lastIndex` is ToLength'd and Set on the matcher. The result
/// is a RegExp String Iterator (`%RegExpStringIteratorPrototype%`, 22.2.9)
/// whose `next` (22.2.9.2.1, `next_owned`) runs RegExpExec(matcher, S)
/// through the property lookup, reads the match's `0` (ToString) and, on
/// an empty match, the matcher's `lastIndex` and Sets it; it yields every
/// match but `null`. RegExpExec gives an Object or null, a TypeError
/// otherwise, so no yielded value is `undefined` either.
fn match_all(m: &mut Model, call: CallId, recv: NodeId) {
    let c = m.calls[call as usize].clone();
    let k = m.atom("constructor");
    let cn = m.node_l("species-constructor");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
            region: m.thrown,
        },
    );
    // SpeciesConstructor: `constructor` undefined or a species of
    // undefined/null is `%RegExp%`.
    let sc = m.node_l("species");
    let rx = m.tok(TokKind::Builtin(BuiltinNs::RegExp));
    m.add_tok(sc, rx);
    let sp = m.atom(&format!("{WK}species"));
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sp),
            dst: sc,
            region: m.thrown,
        },
    );
    read_prim(m, recv, "flags", "@@matchAll flags ToString");
    let fl = str_node(m);
    let matcher = construct(m, call, sc, vec![recv, fl]);
    read_prim(m, recv, "lastIndex", "@@matchAll lastIndex ToLength");
    let li = m.atom("lastIndex");
    let vals = m.node_l("matchAll-match");
    if let Some(&s) = c.arg(0) {
        // Set(matcher, "lastIndex", ToLength(lastIndex)) here and, after an
        // empty match, AdvanceStringIndex in `next`: a Number each time.
        let q = m.node_l("matchAll-lastIndex");
        m.add_prim(q, prim::NUM);
        let site = m.anon_post_site("RegExp.prototype[@@matchAll] lastIndex");
        m.cons(
            matcher,
            Cons::Store {
                key: Key::Named(li),
                src: q,
                site,
                region: m.thrown,
            },
        );
        let r = method_call(m, call, matcher, "exec", vec![s]);
        read_prim(m, r, "0", "RegExp String Iterator match ToString");
        read_prim(
            m,
            matcher,
            "lastIndex",
            "RegExp String Iterator lastIndex ToLength",
        );
        m.cons(r, Cons::NotNullish { dst: vals });
    }
    let it = collections::iter_over(m, call, members::REGEXP_STRING_ITERATOR, vals);
    ret_tok(m, call, it);
}

/// `Construct(ctor, args)` the builtin makes while it runs.
#[track_caller]
fn construct(m: &mut Model, by: CallId, ctor: NodeId, args: Vec<NodeId>) -> NodeId {
    let ret = m.node_l("builtin-new");
    m.set_native_frame(ret, m.call_run(by));
    let call = m.calls.len() as CallId;
    let _call = m.chain_call(
        by,
        0,
        ctor,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args,
            spread: vec![],
            ret,
            site: call,
            region: m.calls[by as usize].region,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, call| m.cons(tg, Cons::New { call }),
    );
    ret
}
