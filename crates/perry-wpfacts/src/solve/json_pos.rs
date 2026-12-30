//! JSON tree positions (BATCHB26, fold BATCHB27). ECMA-262 25.5.1
//! JSON.parse makes every object and array of its result a fresh, distinct
//! object: no object of a parse sits at two positions until the program
//! aliases one. A JSON token stands for the objects at one POSITION CLASS
//! of the tree of one parse site. Each class has an object token and an
//! array token (`JsonPos::obj`, `JsonPos::arr`); a step is a name the
//! program text names (`P.k`, rule R-JSON-NAME-TEXT, `crate::json_names`),
//! the wildcard under any other key (`P.*`, an object's `field_any`) or the
//! element class of an array (`A[]`, its `field_any`). The wildcard class
//! also names its parent's last step (`JsonParent`): `nodes.*` and
//! `extras.*` are two classes.
//!
//! The children live in the parent's field nodes and are born when the
//! node is made (`field_r`, `field_any`), so every reader of the node sees
//! them. A JSON object's named fields read `named_any` (the values stored
//! under a key no store named), never its wildcard children: two named
//! children are distinct objects, while an unknown key reads all of them.
//! The field of a name the text does not name holds the wildcard class
//! itself: the object under that key is one of the unnamed children, and
//! a reader of the unnamed keys holds the same token for it.
//! Symbol and internal keys birth no child: a JSON object has no own
//! property under them.
//!
//! FOLD: a class is keyed by its parse root and the LAST step of its path
//! (`Model::json_class`): every object whose path ends in the same step
//! shares the class's tokens, a merge of copies, never a dropped flow. The
//! set is finite: steps are the names the program text names plus `*` and
//! `[]`, whatever names the solver asks for.
//! (Keyed by the last TWO steps, the three.js skin solve ran out of memory:
//! BATCHB27 m18.) Fields stay per class: a store into `j.a.x` is not read
//! from `j.b.x`, while `j.a.c` and `j.b.c` are one class.
//!
//! An unknown-key store whose receiver and value both hold the classes of
//! one parse puts every class into every class's `named_any`, and so into
//! every named field node (three.js skin, BATCHB28). With the for-in copy
//! of GLTFLoader read by own key (`forin_copy`) and Object.assign of an
//! Array stored by index (`spread_fields`) no such store is left on the
//! three.js loader path. A program that does store that way pays the fill;
//! one field set per parse is the remedy to measure then, before a class
//! merge on alias (a merge gives up the disjointness of the classes).
//!
//! An object class keeps two any-key nodes: `field_any` holds the wildcard
//! children and everything written under an unknown key, `named_any` the
//! unknown-key writes alone (what a named read may also find,
//! `any_key_node`). A reader of the keys no name lists (a for-in, a copy of
//! the own keys) reads `field_any`.
use super::*;

impl Model {
    /// The root position class of one parse: object `obj`, array `arr`.
    pub(crate) fn json_root(&mut self, obj: Tok, arr: Tok) {
        let pos = JsonPos {
            root: obj,
            step: JsonStep::Root,
            obj,
            arr,
        };
        self.json_pos.entry(obj).or_insert(pos);
        self.json_pos.entry(arr).or_insert(pos);
    }

    /// The tokens of the NESTED objects and arrays of one parse whose
    /// result is `root` or `arr` (without position classes). ECMA-262
    /// 25.5.1 ParseJSON makes every object and array of the tree fresh and
    /// returns only the result: nothing nested in the tree is the result,
    /// so the result keeps its own two tokens and every nested object (or
    /// array) shares one. A program store still links any object anywhere,
    /// through the ordinary edges.
    ///
    /// FRESHSITE R2: the inner pair is a function of the result pair: one
    /// per parse birth (`json_inner_of`), however often the parse runs. A
    /// new pair per evaluation abstracts nothing the result's tokens do not
    /// already stand for (every parse at that birth), and minted one new
    /// object and array template per run of JSON.parse.
    pub(crate) fn json_inner(&mut self, root: Tok, arr: Tok) -> (Tok, Tok) {
        if let Some(&pair) = self.json_inner_of.get(&(root, arr)) {
            return pair;
        }
        let disp = |m: &Model, t: Tok| match m.toks[t as usize] {
            TokKind::Obj(tm, c) => (c, m.tmpls[tm as usize].display.clone()),
            _ => unreachable!("a JSON result is an object token"),
        };
        let (c, d) = disp(self, root);
        let o = self.json_clone(root, c, format!("{d}~inner"));
        let (c, d) = disp(self, arr);
        let a = self.json_clone(arr, c, format!("{d}~inner"));
        self.json_inner_of.insert((root, arr), (o, a));
        (o, a)
    }

    /// Is `t` the object token of a JSON position class?
    pub(crate) fn is_json_obj_pos(&self, t: Tok) -> bool {
        self.json_pos.get(&t).is_some_and(|p| p.obj == t)
    }

    /// Node `n` of JSON position `p` under `step` (a named field, the
    /// wildcard or the elements) holds the child class and any primitive.
    pub(crate) fn json_child(&mut self, p: Tok, step: JsonStep, n: NodeId) {
        let Some(&pos) = self.json_pos.get(&p) else {
            return;
        };
        let key = (pos.root, step);
        let (o, a) = match self.json_class.get(&key) {
            Some(&pair) => pair,
            None => self.json_birth(key),
        };
        self.add_tok(n, o);
        self.add_tok(n, a);
        // Positions are on only without a reviver (25.5.1 ParseJSON).
        self.add_prim(n, prim::JSON);
    }

    /// The step to the children of `t` no name of their own holds: the
    /// wildcard class of an object position, keyed by the last step of `t`
    /// (R-JSON-WILD-PARENT), or the element class of an array position.
    pub(crate) fn json_any_step(&self, t: Tok) -> JsonStep {
        match self.is_json_obj_pos(t) {
            true => JsonStep::Any(match self.json_pos[&t].step {
                _ if self.json_wild_parent_sabotage => JsonParent::Other,
                JsonStep::Named(a) => JsonParent::Named(a),
                JsonStep::Root => JsonParent::Root,
                JsonStep::Any(_) | JsonStep::Elem => JsonParent::Other,
            }),
            false => JsonStep::Elem,
        }
    }

    fn json_birth(&mut self, key: (Tok, JsonStep)) -> (Tok, Tok) {
        let (root, step) = key;
        let JsonPos { obj, arr, .. } = self.json_pos[&root];
        let (ctx, base) = match self.toks[root as usize] {
            TokKind::Obj(tm, c) => (c, self.tmpls[tm as usize].display.clone()),
            _ => (NO_CTX, String::new()),
        };
        let label = |m: &Model, s: JsonStep| match s {
            JsonStep::Named(a) => format!(".{}", m.atoms[a as usize]),
            JsonStep::Any(JsonParent::Named(a)) => format!(".{}.*", m.atoms[a as usize]),
            JsonStep::Any(JsonParent::Root) => ".^.*".to_string(),
            JsonStep::Any(JsonParent::Other) => ".*".to_string(),
            JsonStep::Elem => "[]".to_string(),
            JsonStep::Root => String::new(),
        };
        let path = format!("{base}~{}", label(self, step));
        let o = self.json_clone(obj, ctx, path.clone());
        let a = self.json_clone(arr, ctx, format!("{path}:arr"));
        let pos = JsonPos {
            root,
            step,
            obj: o,
            arr: a,
        };
        self.json_pos.insert(o, pos);
        self.json_pos.insert(a, pos);
        self.json_class.insert(key, (o, a));
        self.rel(|| format!("jsonpos {o} {a} root={root}"));
        (o, a)
    }

    pub(super) fn json_clone(&mut self, like: Tok, ctx: CallId, display: String) -> Tok {
        let TokKind::Obj(tm, _) = self.toks[like as usize] else {
            unreachable!("a JSON root is an object token")
        };
        let mut t = self.tmpls[tm as usize].clone();
        t.display = display;
        t.named_writes = false;
        let ntm = self.tmpls.len() as TmplId;
        self.tmpls.push(t);
        self.tok(TokKind::Obj(ntm, ctx))
    }

    /// Diagnostic (`PERRY_FACTS_ABORT_TOP`): where the points-to entries sit
    /// when a solve stops on its bound.
    pub(crate) fn abort_top(&self) {
        let json = |t: Tok| self.json_pos.contains_key(&t);
        let mut lab: crate::pts::FxHashMap<&'static str, (u64, u64, u64)> = Default::default();
        let (mut tot, mut tj, mut nj) = (0u64, 0u64, 0u64);
        let mut big: Vec<(usize, NodeId)> = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let l = n.pts.len();
            if l == 0 {
                continue;
            }
            let js = n.pts.to_sorted().iter().filter(|&&t| json(t)).count() as u64;
            tot += l as u64;
            tj += js;
            nj += (js > 0) as u64;
            let e = lab.entry(self.labels[i]).or_default();
            e.0 += l as u64;
            e.1 += js;
            e.2 += 1;
            big.push((l, i as NodeId));
        }
        eprintln!(
            "perry: wpfacts abort-top total={tot} json_entries={tj} nodes_with_json={nj} json_toks={}",
            self.json_pos.len()
        );
        let mut ls: Vec<_> = lab.into_iter().collect();
        ls.sort_by_key(|a| std::cmp::Reverse(a.1.0));
        for (l, (s, j, c)) in ls.iter().take(15) {
            eprintln!("perry: wpfacts abort-label {l} sum={s} json={j} nodes={c}");
        }
        big.sort_unstable_by(|a, b| b.cmp(a));
        for (k, &(l, n)) in big.iter().take(40).enumerate() {
            let f = self.node_fn[n as usize];
            let fname = match f == NO_FN {
                true => "-".to_string(),
                false => self.funcs[f as usize].name.clone(),
            };
            let toks = self.nodes[n as usize].pts.to_sorted();
            let js = toks.iter().filter(|&&t| json(t)).count();
            let mut line = format!(
                "perry: wpfacts abort-node #{n} {} fn={fname} pts={l} json={js}",
                self.labels[n as usize]
            );
            if k < 5 {
                let other: Vec<String> = toks
                    .iter()
                    .filter(|&&t| !json(t))
                    .take(6)
                    .map(|&t| self.tok_name(t))
                    .collect();
                let jn: Vec<String> = toks
                    .iter()
                    .filter(|&&t| json(t))
                    .take(4)
                    .map(|&t| self.tok_name(t))
                    .collect();
                line += &format!(" other={other:?} jsonsome={jn:?}");
            }
            eprintln!("{}", line.chars().take(900).collect::<String>());
        }
    }
}
