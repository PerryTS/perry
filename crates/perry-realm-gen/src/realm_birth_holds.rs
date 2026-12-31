//! The realm-born objects the runtime never reads a member of on its own
//! (RTOBJ25 S3; owner 2026-11-24 RTREAD: "the runtime reads X by name" is
//! derived from runtime code, never written down).
//!
//! A realm-born object P is made by one `realm_decl! { birth ..; realm {
//! "NAME", .. } }` in its birth function F. The runtime holds P through F's
//! result and through the statics F keeps it in (`S.with(..)` in F). Every
//! other hold of P is walked over the runtime source: each place a hold's
//! value goes must be one that reads no member of P:
//!
//! - returned: the function's callers hold P (to a fixpoint); an extern ABI
//!   function hands P to compiled code, whose reads the compiler models at
//!   their program sites;
//! - a value-preserving step (`Some`, `from_bits`, `root_nanbox_f64`,
//!   `get_nanbox_f64`, `unwrap_or(_else)`, `then`, a closure's value, a
//!   match arm's value, a `let` / `if let` binding whose uses are walked);
//! - the slot cell itself (`get`, `set` of the slot, a `!= 0` test) and the
//!   GC's root visit of the slot's bits (`visit_*`): no member read;
//! - the [[Prototype]] of an object an extern ABI function makes
//!   (`js_object_set_prototype_of(o, P)`): the object is compiled code's
//!   value, which the runtime reads only as a handed value (owner 2026-11-23
//!   runtime contract);
//! - the `prototype` static of X when P is `X.prototype`
//!   (`closure_set_dynamic_prop`): reported as a container, which the solver
//!   checks against its rule for X's statics;
//! - a parameter its callee never uses (`_x`), or a parameter whose own uses
//!   are walked the same way;
//! - an expression statement's discarded value.
//!
//! The birth expression itself is walked the same way from the birth
//! function: there P may also be the receiver of a member write of its own
//! (`WRITERS`, the construction of its declared members, before any other
//! code holds P) and be put in its slot. Anything else is a read the walk
//! cannot rule out: P is not listed (the solver keeps its E20 rule).
use super::*;

/// Calls whose value is their argument's value (or a closure argument's).
const SAME_VALUE: &[&str] = &[
    "Some",
    "from_bits",
    "root_nanbox_f64",
    "js_nanbox_get_pointer",
    "unwrap_or",
    "unwrap_or_else",
    "then",
    "with",
    "get_nanbox_f64",
    "copied",
    "to_bits",
    // The NaN-box encoding of a pointer (value/nanbox.rs): the same object.
    "js_nanbox_pointer",
];

/// The runtime's own-member writers (`obj`, ..): in the birth function,
/// the construction of P's declared members.
const WRITERS: &[&str] = &[
    "js_object_set_field",
    "set_property_attrs",
    "set_accessor_descriptor",
    "closure_set_dynamic_prop",
];

/// What one birth's walk found.
pub struct Holds {
    /// The containers P is a static of (`X.prototype`).
    pub containers: BTreeSet<String>,
    /// The holds the walk could not classify (empty: P is unread).
    pub reads: Vec<String>,
}

struct Walk<'c, 's> {
    cx: &'c Cx<'s>,
    skips: &'c [Vec<(usize, usize)>],
    name: &'c str,
    birth: usize,
    slots: BTreeSet<String>,
    holders: BTreeSet<String>,
    work: Vec<String>,
    /// The parameters walked: (callee, parameter, caller, call start).
    params: BTreeSet<(usize, usize, usize, usize)>,
    /// The parameter walks in progress.
    ctx: Vec<ParamWalk>,
    /// Closure parameters bound to one of P's slots (`S.with(|slot| ..)`).
    slot_vars: BTreeSet<(usize, String)>,
    /// Macro expansions being walked.
    macros: Vec<MacroWalk>,
    out: Holds,
    depth: u32,
    /// The carrier expressions already walked, each with the parameter walk
    /// that reached it.
    seen: BTreeSet<(usize, usize, usize, Option<ParamWalk>)>,
}

/// A callee that got P as an argument. If it returns the parameter, P goes to
/// the call's value.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ParamWalk {
    callee: usize,
    caller: usize,
    call_start: usize,
    call_end: usize,
}

struct MacroWalk {
    vars: Vec<String>,
    /// The token ranges of the call's arguments, in the order of `vars`.
    args: Vec<(usize, usize)>,
}

/// The start of the path or receiver chain ending at token `i`
/// (`crate::a::f`, `scope.root`, `x.get()`).
fn chain_start(ts: &[Token<'_>], mut i: usize) -> usize {
    loop {
        if i >= 2 && matches!(ts[i - 1].text, "::" | ".") {
            let mut j = i - 2;
            if ts[j].text == ")" {
                // `a.b().c`: step over the call.
                let mut depth = 0i32;
                loop {
                    match ts[j].text {
                        ")" | "]" | "}" => depth += 1,
                        "(" | "[" | "{" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    if j == 0 {
                        return i;
                    }
                    j -= 1;
                }
                // `(e).c`: the group starts the chain; `b().c`: `b` does.
                if j == 0
                    || !ts[j - 1]
                        .text
                        .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                {
                    return j;
                }
                j -= 1;
            }
            i = j;
        } else {
            return i;
        }
    }
}

/// The innermost bracket open before `a` that encloses `a` (None: top).
fn enclosing(ts: &[Token<'_>], lo: usize, a: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut j = a;
    while j > lo {
        j -= 1;
        match ts[j].text {
            ")" | "]" | "}" => depth += 1,
            "(" | "[" | "{" => {
                if depth == 0 {
                    return Some(j);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

impl<'c, 's> Walk<'c, 's> {
    fn ts(&self, f: usize) -> &'c [Token<'s>] {
        &self.cx.toks[self.cx.fs[f].file]
    }

    fn read(&mut self, f: usize, i: usize, why: &str) {
        let at = self.cx.line(self.cx.fs[f].file, i);
        self.out
            .reads
            .push(format!("{at}: {why} (in {})", self.cx.fs[f].name));
    }

    fn returns(&mut self, f: usize) {
        // A parameter's value returned: the call's value.
        if let Some(&walk) = self.ctx.last()
            && walk.callee == f
        {
            let saved = self.ctx.pop();
            self.value(walk.caller, walk.call_start, walk.call_end);
            self.ctx.extend(saved);
            return;
        }
        let name = self.cx.fs[f].name.clone();
        if self.holders.insert(name.clone()) {
            self.work.push(name);
        }
    }

    /// The uses of local `id` in `f` after token `from`.
    fn local_uses(&mut self, f: usize, from: usize, end: usize, id: &str) {
        let ts = self.ts(f);
        for u in from..end {
            if ts[u].text == id
                && ts[u - 1].text != "."
                && ts[u + 1].text != ":"
                && !(ts[u - 1].text == "let" || ts[u - 1].text == "mut")
            {
                self.value(f, u, u);
            }
        }
    }

    /// The carrier expression `a..=b` (tokens of `f`'s file) holds P.
    fn value(&mut self, f: usize, a: usize, b: usize) {
        // One unclassified hold settles the birth; each expression once.
        let at = self.ctx.last().copied();
        if !self.out.reads.is_empty() || !self.seen.insert((f, a, b, at)) {
            return;
        }
        self.depth += 1;
        if self.depth > 64 {
            self.read(f, a, "walk too deep");
            self.depth -= 1;
            return;
        }
        self.value_at(f, a, b);
        self.depth -= 1;
    }

    fn value_at(&mut self, f: usize, mut a: usize, mut b: usize) {
        let ts = self.ts(f);
        let (b0, b1) = self.cx.fs[f].body;
        // Postfix steps that keep the value.
        loop {
            if ts[b + 1].text == "."
                && ts[b + 3].text == "("
                && SAME_VALUE.contains(&ts[b + 2].text)
            {
                b = close(ts, b + 3).unwrap_or(b1);
            } else if ts[b + 1].text == "?" {
                b += 1;
            } else if ts[b + 1].text == "as" {
                b += 2;
                while matches!(ts[b].text, "*" | "mut" | "const") || ts[b + 1].text == "::" {
                    b += if ts[b + 1].text == "::" { 2 } else { 1 };
                }
            } else {
                break;
            }
        }
        if ts[b + 1].text == "." {
            // A method of P that is not a value step: a slot cell's
            // `get` / `set` is read below; anything else is a use of P.
            let m = ts[b + 2].text;
            if a == b && self.slot_vars.contains(&(f, ts[a].text.to_string())) {
                match m {
                    "get" => return self.value(f, a, b + 4),
                    "set" => return,
                    _ => {}
                }
            }
            return self.read(f, b + 2, &format!("method `{m}` on P"));
        }
        if ts[b + 1].text == "."
            && matches!(ts[b + 2].text, "is_null" | "is_pointer")
            && ts[b + 3].text == "("
        {
            return; // a test of the word, no read
        }
        if matches!(ts[b + 1].text, "!=" | "==") {
            return; // a test of the bits, no read
        }
        if a > 0 && ts[a - 1].text == "mut" && ts[a - 2].text == "&" {
            a -= 2;
        } else if a > 0 && ts[a - 1].text == "&" {
            a -= 1;
        }
        let p = ts[a - 1].text;
        let n = ts[b + 1].text;
        if p == "return" {
            return self.returns(f);
        }
        if b + 1 == b1 && matches!(p, ";" | "{" | "}") {
            return self.returns(f);
        }
        if n == ";" && matches!(p, ";" | "{" | "}") {
            return; // discarded
        }
        if p == "=" && matches!(n, ";" | "{" | "else") {
            // `let PAT = E;` / `if let Some(x) = E {`
            let Some(l) = (b0..a)
                .rev()
                .take_while(|&j| !matches!(ts[j].text, ";" | "{" | "}"))
                .find(|&j| ts[j].text == "let")
            else {
                return self.read(f, a, "assigned");
            };
            // The scope of the binding: the `if let` block, or the rest of
            // the block holding the `let`.
            let end = if n == "{" {
                close(ts, b + 1).unwrap_or(b1)
            } else {
                enclosing(ts, b0, l)
                    .and_then(|o| close(ts, o))
                    .unwrap_or(b1)
            };
            for j in l + 1..a - 1 {
                let t = ts[j].text;
                if t.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                    && !matches!(t, "mut" | "ref" | "_")
                    && ts[j + 1].text != "("
                {
                    self.local_uses(f, b + 1, end, t);
                }
            }
            return;
        }
        if p == "=>" && matches!(n, "," | "}") {
            // A match arm's value: the match's value.
            if let Some(o) = enclosing(ts, b0, a)
                && let Some(m) = (b0..o).rev().find(|&j| ts[j].text == "match")
                && find0(ts, m + 1, o, |t| t == "{").is_none()
            {
                let c = close(ts, o).unwrap_or(b1);
                return self.value(f, m, c);
            }
            return self.read(f, a, "match arm");
        }
        let Some(o) = enclosing(ts, b0, a) else {
            return self.read(f, a, "outside an expression");
        };
        let c = close(ts, o).unwrap_or(b1);
        if ts[o].text == "{" {
            if b + 1 == c && matches!(p, ";" | "{" | "}") {
                // A block's value: a closure body or `if` / `else` branch.
                if matches!(ts[o - 1].text, "|" | "||") {
                    // A closure body: the closure is a call argument.
                    return self.value(f, o, c);
                }
                let s = (b0..o)
                    .rev()
                    .find(|&j| matches!(ts[j].text, ";" | "{" | "}"))
                    .unwrap_or(b0);
                if matches!(ts[s + 1].text, "if" | "match" | "unsafe") || ts[o - 1].text == "else" {
                    let e = (s + 1..b1).find(|&j| ts[j].text == "{").and_then(|j| {
                        let mut k = close(ts, j)?;
                        while ts[k + 1].text == "else" {
                            k = close(ts, (k + 1..b1).find(|&j| ts[j].text == "{")?)?;
                        }
                        Some(k)
                    });
                    if let Some(e) = e {
                        return self.value(f, s + 1, e);
                    }
                }
            }
            return self.read(f, a, "in a block");
        }
        if ts[o].text != "(" {
            return self.read(f, a, "in a bracket");
        }
        let args = arguments(ts, o).unwrap_or_default();
        let Some(j) = args.iter().position(|&(x, y)| x <= a && b < y) else {
            return self.read(f, a, "argument");
        };
        let (x, y) = args[j];
        // A closure argument `|..| E`.
        let closure = matches!(ts[x].text, "|" | "||");
        if closure {
            let bar = if ts[x].text == "||" {
                Some(x)
            } else {
                (x + 1..a).find(|&k| ts[k].text == "|")
            };
            if bar.is_none_or(|k| k + 1 != a || b + 1 != y) {
                return self.read(f, a, "inside a closure");
            }
        } else if x != a || b + 1 != y {
            return self.read(f, a, "inside an argument");
        }
        let macro_call = ts[o - 1].text == "!";
        let callee = if macro_call {
            ts[o - 2].text
        } else {
            ts[o - 1].text
        };
        let call_start = chain_start(ts, if macro_call { o - 2 } else { o - 1 });
        if macro_call {
            if callee == "matches" {
                return;
            }
            return self.macro_arg(f, o, j, args);
        }
        if SAME_VALUE.contains(&callee) || (closure && callee == "map") {
            return self.value(f, call_start, c);
        }
        if callee == "js_object_set_prototype_of" && j == 1 && !closure {
            if self.cx.fs[f].abi {
                return;
            }
            return self.read(f, a, "prototype of an object outside an ABI entry");
        }
        if callee == "closure_set_dynamic_prop" && j == 2 {
            let key = self.key_text(f, args[1]);
            let container = self.name.strip_suffix(".prototype");
            return match (key.as_deref(), container) {
                (Some("prototype"), Some(x)) => {
                    self.out.containers.insert(format!("{x}.prototype"));
                }
                _ => self.read(f, a, "stored as a property"),
            };
        }
        if ts[o - 2].text == "." && !closure {
            if callee.starts_with("visit_") {
                return; // the GC's root visit
            }
            if callee == "set" && self.slot_vars.contains(&(f, ts[o - 3].text.to_string())) {
                return; // written back to P's slot
            }
            return self.read(f, a, &format!("argument of method `{callee}`"));
        }
        if WRITERS.contains(&callee) && j == 0 && f == self.birth && !closure {
            return; // the birth writes P's own members
        }
        if callee.starts_with("runtime_write_barrier") && !closure {
            return; // the GC's barrier on the stored bits
        }
        // A runtime function's parameter.
        let cands = self.cx.by_name.get(callee).cloned().unwrap_or_default();
        if cands.len() != 1 || closure {
            return self.read(f, a, &format!("argument of `{callee}`"));
        }
        let g = cands[0];
        let Some(param) = self.cx.fs[g].params.get(j).map(|p| p.name.clone()) else {
            return self.read(f, a, &format!("argument of `{callee}`"));
        };
        if self.params.insert((g, j, f, call_start)) {
            // A slot cell passed beside P stays P's slot in the callee.
            for (k, &(x, y)) in args.iter().enumerate() {
                if y == x + 1
                    && self.slot_vars.contains(&(f, ts[x].text.to_string()))
                    && let Some(p) = self.cx.fs[g].params.get(k)
                {
                    self.slot_vars.insert((g, p.name.clone()));
                }
            }
            let gts = self.ts(g);
            let (g0, g1) = self.cx.fs[g].body;
            if (g0..g1).any(|u| gts[u].text == param) {
                self.ctx.push(ParamWalk {
                    callee: g,
                    caller: f,
                    call_start,
                    call_end: c,
                });
                self.local_uses(g, g0, g1, &param);
                self.ctx.pop();
            }
        }
    }

    /// The literal key of a call argument, or a macro variable's literal.
    fn key_text(&self, f: usize, (x, y): (usize, usize)) -> Option<String> {
        let ts = self.ts(f);
        if y == x + 1 {
            return ts[x].string.clone();
        }
        if y == x + 2 && ts[x].text == "$" {
            let MacroWalk { vars, args } = self.macros.last()?;
            let k = vars.iter().position(|v| v == ts[x + 1].text)?;
            let (p, q) = args[k];
            return (q == p + 1).then(|| ts[p].string.clone()).flatten();
        }
        None
    }

    /// Argument `j` of a `name!(..)` call at `o`: walk the macro's body.
    fn macro_arg(&mut self, f: usize, o: usize, j: usize, args: Vec<(usize, usize)>) {
        let ts = self.ts(f);
        let name = ts[o - 2].text;
        let (b0, _) = self.cx.fs[f].body;
        let Some(m) = (b0..o).find(|&k| ts[k].text == "macro_rules" && ts[k + 2].text == name)
        else {
            return self.read(f, o, &format!("argument of macro `{name}!`"));
        };
        // `macro_rules! name { ($a:frag, $b:frag) => {{ body }}; }`
        let rules = (m..o).find(|&k| ts[k].text == "{").unwrap_or(o);
        let pat = rules + 1;
        let pat_end = close(ts, pat).unwrap_or(o);
        let vars: Vec<String> = (pat..pat_end)
            .filter(|&k| ts[k].text == "$")
            .map(|k| ts[k + 1].text.to_string())
            .collect();
        let body = pat_end + 2;
        let body_end = close(ts, body).unwrap_or(o);
        let Some(var) = vars.get(j).cloned() else {
            return self.read(f, o, "macro argument");
        };
        self.macros.push(MacroWalk { vars, args });
        for k in body..body_end {
            if ts[k].text == "$" && ts[k + 1].text == var {
                self.value(f, k, k + 1);
            }
        }
        self.macros.pop();
    }

    /// Every hold of P: calls of the holder functions, uses of the slots.
    fn run(&mut self) {
        let cx = self.cx;
        for slot in self.slots.clone() {
            for (k, ts) in cx.toks.iter().enumerate() {
                for i in 1..ts.len().saturating_sub(4) {
                    if ts[i].text != slot || in_ranges(&self.skips[k], i) {
                        continue;
                    }
                    let Some(f) = cx.owners[k][i] else {
                        continue; // the static's declaration
                    };
                    if f == self.birth {
                        continue;
                    }
                    if ts[i + 1].text == "."
                        && ts[i + 2].text == "with"
                        && ts[i + 3].text == "("
                        && ts[i + 4].text == "|"
                    {
                        let var = ts[i + 5].text.to_string();
                        self.slot_vars.insert((f, var.clone()));
                        let c = close(ts, i + 3).unwrap_or(ts.len() - 1);
                        let closer = (i + 6..c).find(|&k| ts[k].text == "|").unwrap_or(c);
                        for u in closer + 1..c {
                            if ts[u].text == var && ts[u - 1].text != "." {
                                self.value(f, u, u);
                            }
                        }
                    } else {
                        self.read(f, i, &format!("slot `{slot}` used outside `with`"));
                    }
                }
            }
        }
        while let Some(h) = self.work.pop() {
            for (k, ts) in cx.toks.iter().enumerate() {
                for i in 1..ts.len().saturating_sub(1) {
                    if ts[i].text != h || ts[i - 1].text == "fn" || in_ranges(&self.skips[k], i) {
                        continue;
                    }
                    let Some(f) = cx.owners[k][i] else {
                        continue;
                    };
                    if cx.fs[f].name == h {
                        continue; // recursion
                    }
                    if ts[i + 1].text != "(" {
                        if ts[i - 1].text == "." || ts[i + 1].text == ":" {
                            continue; // a field or local of the same name
                        }
                        let abi = cx
                            .by_name
                            .get(h.as_str())
                            .is_some_and(|v| v.iter().all(|&g| cx.fs[g].abi));
                        if !abi {
                            self.read(f, i, &format!("holder `{h}` used as a value"));
                        }
                        continue;
                    }
                    let c = close(ts, i + 1).unwrap_or(ts.len() - 1);
                    let s = chain_start(ts, i);
                    self.value(f, s, c);
                }
            }
        }
    }
}

/// Every realm birth's holds (by realm name).
pub fn read(runtime_src: &Path) -> Result<BTreeMap<String, Holds>, String> {
    holds(&sources(runtime_src)?)
}

fn holds(srcs: &[Src]) -> Result<BTreeMap<String, Holds>, String> {
    let toks: Vec<Vec<Token<'_>>> = srcs
        .iter()
        .map(|s| rust_tokens(&s.text).map_err(|e| format!("{}: {e}", s.path.display())))
        .collect::<Result<_, String>>()?;
    let skips: Vec<_> = toks.iter().map(|ts| skipped(ts)).collect();
    let mut fs = Vec::new();
    for (k, ts) in toks.iter().enumerate() {
        functions(k, ts, &skips[k], &mut fs);
    }
    let mut owners: Vec<Vec<Option<usize>>> = toks.iter().map(|ts| vec![None; ts.len()]).collect();
    let mut by_size: Vec<usize> = (0..fs.len()).collect();
    by_size.sort_by_key(|&k| std::cmp::Reverse(fs[k].body.1 - fs[k].body.0));
    for k in by_size {
        let f = &fs[k];
        for slot in &mut owners[f.file][f.body.0 + 1..f.body.1] {
            *slot = Some(k);
        }
    }
    let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (k, f) in fs.iter().enumerate() {
        by_name.entry(f.name.clone()).or_default().push(k);
    }
    let cx = Cx {
        srcs,
        toks,
        fs,
        owners,
        by_name,
    };
    let mut out = BTreeMap::new();
    for (k, ts) in cx.toks.iter().enumerate() {
        for i in 0..ts.len().saturating_sub(4) {
            if ts[i].text != "realm_decl"
                || ts[i + 1].text != "!"
                || ts[i + 3].text != "birth"
                || in_ranges(&skips[k], i)
            {
                continue;
            }
            let end = close(ts, i + 2).unwrap_or(ts.len() - 1);
            let Some(r) = (i..end).find(|&j| ts[j].text == "realm" && ts[j + 1].text == "{") else {
                continue;
            };
            let Some(name) = ts[r + 2].string.clone() else {
                continue;
            };
            let Some(birth) = cx.owners[k][i] else {
                continue;
            };
            let (b0, b1) = cx.fs[birth].body;
            let slots: BTreeSet<String> = (b0..b1)
                .filter(|&j| {
                    ts[j + 1].text == "."
                        && ts[j + 2].text == "with"
                        && ts[j].text.len() > 1
                        && ts[j]
                            .text
                            .chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                })
                .map(|j| ts[j].text.to_string())
                .collect();
            let mut w = Walk {
                cx: &cx,
                skips: &skips,
                name: &name,
                birth,
                slots,
                holders: BTreeSet::new(),
                work: Vec::new(),
                params: BTreeSet::new(),
                ctx: Vec::new(),
                slot_vars: BTreeSet::new(),
                macros: Vec::new(),
                out: Holds {
                    containers: BTreeSet::new(),
                    reads: Vec::new(),
                },
                depth: 0,
                seen: BTreeSet::new(),
            };
            w.returns(birth);
            // The birth body: where its value goes (the slot, P's own
            // member writes, its result).
            for j in b0..b1 {
                if w.slots.contains(ts[j].text)
                    && ts[j + 1].text == "."
                    && ts[j + 2].text == "with"
                    && ts[j + 4].text == "|"
                {
                    w.slot_vars.insert((birth, ts[j + 5].text.to_string()));
                }
            }
            let s = chain_start(ts, i);
            w.value(birth, s, end);
            w.run();
            // A name born at more than one site: every birth's holds.
            let h = out.entry(name.clone()).or_insert_with(|| Holds {
                containers: BTreeSet::new(),
                reads: Vec::new(),
            });
            h.containers.extend(w.out.containers);
            h.reads.extend(w.out.reads);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> BTreeMap<String, Holds> {
        holds(&[Src {
            path: PathBuf::from("t.rs"),
            text: text.to_string(),
        }])
        .expect("reads")
    }

    /// The runtime's Module.prototype shape: a slot, its GC scan, a proto
    /// link in an ABI entry, the container static. Then each way a hold
    /// reads P: a member read through the slot, a store into another
    /// object, an unknown callee in the birth.
    const BIRTH: &str = "fn store_root(slot: &Cell<u64>, value: f64) -> f64 { slot.set(value.to_bits()); value }\n\
        fn proto_value(_m: f64) -> f64 { P_SLOT.with(|slot| { let bits = slot.get(); if bits != 0 { return f64::from_bits(bits); }\n\
          let proto = scope.root_nanbox_f64(js_nanbox_pointer(realm_decl! { birth alloc(1); realm { \"X.prototype\", members = { m; }; } }));\n\
          store_root(slot, proto.get_nanbox_f64()); js_object_set_field(js_nanbox_get_pointer(proto.get_nanbox_f64()) as *mut H, 0, u); BIRTH_EXTRA proto.get_nanbox_f64() }) }\n\
        fn current() -> Option<f64> { P_SLOT.with(|slot| (slot.get() != 0).then(|| f64::from_bits(slot.get()))) }\n\
        fn for_instance() -> f64 { if let Some(p) = current() { return p; } current().unwrap_or_else(|| proto_value(0.0)) }\n\
        pub extern \"C\" fn make() -> f64 { let o = alloc(2); js_object_set_prototype_of(o, for_instance()); o }\n\
        fn scan(visitor: &mut V) { P_SLOT.with(|slot| { let mut value_bits = slot.get(); if value_bits != 0 { visitor.visit_nanbox_u64_slot(&mut value_bits); slot.set(value_bits); } }); }\n\
        fn attach(x: f64) -> f64 { closure_set_dynamic_prop(js_nanbox_get_pointer(x) as usize, \"prototype\", proto_value(x)); x }\n\
        EXTRA\n";

    fn birth(extra: &str, birth_extra: &str) -> Holds {
        run(&BIRTH
            .replace("BIRTH_EXTRA", birth_extra)
            .replace("EXTRA", extra))
        .remove("X.prototype")
        .expect("born")
    }

    #[test]
    fn a_birth_held_only_by_slot_link_and_container_is_unread() {
        let h = birth("", "");
        assert!(h.reads.is_empty(), "{:#?}", h.reads);
        assert_eq!(h.containers.iter().collect::<Vec<_>>(), ["X.prototype"]);
    }

    #[test]
    fn every_other_hold_is_a_read() {
        for (extra, birth_extra) in [
            (
                "fn r() -> f64 { js_object_get_field(js_nanbox_get_pointer(current().unwrap()) as *mut H, 0) }",
                "",
            ),
            ("fn r() { let p = for_instance(); keep(p); }", ""),
            ("fn r() { P_SLOT.with(|slot| other(slot.get())); }", ""),
            ("", "keep(proto.get_nanbox_f64());"),
            (
                "fn r() { OTHER.with(|c| other(c.get())); }",
                "OTHER.with(|c| c.set(proto.get_nanbox_f64()));",
            ),
            (
                "",
                "GLOBAL.store(proto.get_nanbox_f64().to_bits(), Relaxed);",
            ),
            (
                "fn s() { js_object_set_prototype_of(alloc(2), for_instance()); }",
                "",
            ),
            (
                "fn s(x: f64) { closure_set_dynamic_prop(js_nanbox_get_pointer(x) as usize, \"other\", proto_value(x)); }",
                "",
            ),
        ] {
            let h = birth(extra, birth_extra);
            assert!(!h.reads.is_empty(), "{extra} {birth_extra}: unread");
        }
    }

    /// The runtime itself: `node:module.Module.prototype` is unread (its
    /// one container is `node:module.Module`'s `prototype` static).
    #[test]
    fn module_prototype_is_unread() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../perry-runtime/src");
        let all = read(&src).expect("reads");
        let m = &all["node:module.Module.prototype"];
        assert!(m.reads.is_empty(), "{:#?}", m.reads);
        assert_eq!(
            m.containers.iter().collect::<Vec<_>>(),
            ["node:module.Module.prototype"]
        );
    }
}
