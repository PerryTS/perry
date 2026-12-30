//! A closure maker whose closures are all assigned in the arms of a
//! conditional (`summary/build.rs` `results_in_own_closure`): the captured
//! variables still belong to one call (rule R-ENV-RUN). The maker below is
//! the shape of a proxy factory: the cells are written through a method of
//! the returned closure.

use super::*;

const HEAD: &str = "declare function ext(x?: any): any;
     class Aa { q = 1; }
     class Bb { q = 'b'; }
     class Cc { q = null; }
";
const REAL: &str = r#"
class Nd { isNode = true; toVarIntent(): any { return this; } }
class VarN extends Nd { node: any; name: any; constructor( node: any, name: any = null ) { super(); this.node = node; this.name = name; } }
class PropN extends Nd { nodeType: any; name: any; constructor( nodeType: any, name: any = null ) { super(); this.nodeType = nodeType; this.name = name; } }
const nodeObject = ( val: any, altType: any = null ): any => val;
const nodeArray = ( val: any, altType: any = null ): any => val;
const error = ( ...a: any[] ) => { ext( a ); };
class StackTrace {}
const ShaderNodeProxy: any = function ( NodeClass: any, scope: any = null, factor: any = null, settings: any = null ) {
	function assignNode( node: any ) {
		if ( settings !== null ) {
			node = nodeObject( Object.assign( node, settings ) );
			if ( settings.intent === true ) {
				node = node.toVarIntent();
			}
		} else {
			node = nodeObject( node );
		}
		return node;
	}
	let fn: any, name = scope, minParams: any, maxParams: any;
	function verifyParamsLimit( params: any ) {
		let tslName;
		if ( name ) tslName = /[a-z]/i.test( name ) ? name + '()' : name;
		else tslName = NodeClass.type;
		if ( minParams !== undefined && params.length < minParams ) {
			error( `TSL: "${ tslName }" parameter length is less than minimum required.`, new StackTrace() );
			return params.concat( new Array( minParams - params.length ).fill( 0 ) );
		} else if ( maxParams !== undefined && params.length > maxParams ) {
			error( `TSL: "${ tslName }" parameter length exceeds limit.`, new StackTrace() );
			return params.slice( 0, maxParams );
		}
		return params;
	}
	if ( scope === null ) {
		fn = ( ...params: any[] ) => {
			return assignNode( new NodeClass( ...nodeArray( verifyParamsLimit( params ) ) ) );
		};
	} else if ( factor !== null ) {
		factor = nodeObject( factor );
		fn = ( ...params: any[] ) => {
			return assignNode( new NodeClass( scope, ...nodeArray( verifyParamsLimit( params ) ), factor ) );
		};
	} else {
		fn = ( ...params: any[] ) => {
			return assignNode( new NodeClass( scope, ...nodeArray( verifyParamsLimit( params ) ) ) );
		};
	}
	fn.setParameterLength = ( ...params: any[] ) => {
		if ( params.length === 1 ) minParams = maxParams = params[ 0 ];
		else if ( params.length === 2 ) [ minParams, maxParams ] = params;
		return fn;
	};
	fn.setName = ( value: any ) => {
		name = value;
		return fn;
	};
	fn.peek = () => minParams;
	return fn;
};
const nodeProxy = ( NodeClass: any, scope: any = null, factor: any = null, settings: any = null ) => new ShaderNodeProxy( NodeClass, scope, factor, settings );
const createVar = nodeProxy( VarN );
const property = nodeProxy( PropN ).setParameterLength( new Aa(), new Bb() );
const v = createVar( 1, 'myVar' ); const p = property( 'vec3', 'x' );
"#;

const A: &str = "fn = ( ...params: any[] ) => {\n\t\treturn assignNode( new NodeClass( ...nodeArray( verifyParamsLimit( params ) ) ) );\n\t};\n";
const C: &str = "fn = ( ...params: any[] ) => {\n\t\treturn assignNode( new NodeClass( scope, ...nodeArray( verifyParamsLimit( params ) ) ) );\n\t};\n";

/// Is an Aa among the receivers of `.q` after `read`, with the three
/// assignments of `fn` replaced by `arms` (None: as written)?
fn aa(arms: Option<&str>, read: &str, sabotage: Option<&str>) -> bool {
    let from = REAL.find("\tif ( scope === null ) {").unwrap();
    let to = REAL.find("\tfn.setParameterLength").unwrap();
    let src = match arms {
        Some(a) => format!("{}{a}{}", &REAL[..from], &REAL[to..]),
        None => REAL.to_string(),
    };
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    let pf = facts_with(&format!("{HEAD}\n{src}\n{read}"), cfg);
    let s = site(&pf, "q");
    s.top || s.receivers.iter().any(|n| n.contains("Aa"))
}

fn forms() -> Vec<Option<String>> {
    vec![
        None,
        Some(format!(
            "\tif ( scope === null ) {{\n\t{A}\t}} else {{\n\t{C}\t}}\n"
        )),
        Some(format!("\tif ( ext() ) {{\n\t{A}\t}} else {{\n\t{C}\t}}\n")),
        Some(format!(
            "\tconst fa = {};\tconst fc = {};\tfn = scope === null ? fa : fc;\n",
            &A[5..A.len() - 2],
            &C[5..C.len() - 2]
        )),
        Some(format!("\t{C}\tif ( scope === null ) {{\n\t{A}\t}}\n")),
        Some(format!("\t{A}")),
    ]
}

#[test]
fn a_closure_assigned_in_an_arm_makes_a_maker() {
    for f in forms() {
        // The other proxy's cell does not hold what this one was given.
        assert!(!aa(f.as_deref(), "createVar.peek().q;", None), "{f:?}");
        // Its own does.
        assert!(aa(f.as_deref(), "property.peek().q;", None), "{f:?}");
    }
}

#[test]
fn without_the_arm_copies_the_proxies_share_the_cell() {
    assert!(aa(None, "createVar.peek().q;", Some("armcopy")));
    assert!(aa(None, "property.peek().q;", Some("armcopy")));
}

#[test]
fn the_maker_run_with_new_or_called() {
    for (a, b) in [
        ("=> new ShaderNodeProxy(", "=> ShaderNodeProxy("),
        ("nodeProxy( VarN )", "new ShaderNodeProxy( VarN )"),
    ] {
        let src = REAL.replace(a, b);
        let pf = facts_with(
            &format!("{HEAD}\n{src}\ncreateVar.peek().q;"),
            FactsConfig::default(),
        );
        let s = site(&pf, "q");
        assert!(!s.top && s.receivers.is_empty(), "{a}: {:?}", s.receivers);
    }
}

const CLASSES: &str = "class Aa { q = 1; }
     class Bb { p = 0; q = 'b'; }
     class Cc { o = 0; p = 0; q = null; }
";

/// Name, source, and per read: the class it holds when run (or ""), the classes it must not hold.
type Attack = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str, &'static str)],
);

/// (name, source, [(read, the class it holds when run or "", classes it must not hold)])
const ATTACKS: &[Attack] = &[
    (
        "arms",
        r#"function mk_arms(c: any): any {
  let cell: any; let fn: any;
  if (c === 0) fn = () => cell; else if (c === 1) fn = () => { const v = cell; return v; }; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_arms = mk_arms(0).set(new Aa()); const b_arms = mk_arms(1).set(new Bb()); const c_arms = mk_arms(2);"#,
        &[
            ("a_arms()", "Aa", "Bb"),
            ("b_arms()", "Bb", "Aa"),
            ("c_arms()", "", "Aa Bb"),
        ],
    ),
    (
        "outside",
        r#"let sh_outside: any = new Cc(); const cached_outside = () => sh_outside;
function mk_outside(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = cached_outside; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
function mkr_outside(c: any): any {
  let cell: any;
  if (c) return cached_outside;
  const fn: any = () => cell; fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_outside = mk_outside(1); a_outside.set(new Aa()); const b_outside = mk_outside(0); b_outside.set(new Bb()); const d_outside = mk_outside(1); d_outside.set(new Aa());
const e_outside = mkr_outside(1); const f_outside = mkr_outside(0).set(new Bb()); const g_outside = mkr_outside(0).set(new Aa());"#,
        &[
            ("a_outside()", "Cc", ""),
            ("b_outside()", "Bb", ""),
            ("a_outside.get()", "Aa", ""),
            ("b_outside.get()", "Bb", ""),
            ("d_outside.get()", "Aa", ""),
            ("e_outside()", "Cc", ""),
            ("f_outside()", "Bb", ""),
            ("g_outside()", "Aa", ""),
        ],
    ),
    (
        "param",
        r#"function mk_param(p: any, c: any): any {
  let cell: any; let fn: any;
  if (c) fn = p; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
const o_param = () => new Cc(); const a_param = mk_param(o_param, 1); a_param.set(new Aa()); const b_param = mk_param(o_param, 0); b_param.set(new Bb());
const e_param = mk_param(b_param, 1); e_param.set(new Aa());"#,
        &[
            ("b_param()", "Bb", ""),
            ("b_param.get()", "Aa", ""),
            ("a_param()", "Cc", ""),
            ("o_param.get()", "Aa", ""),
            ("e_param()", "Bb", ""),
        ],
    ),
    (
        "thisarm",
        r#"function Mk_thisarm(this: any, c: any): any {
  let cell: any;
  this.get = () => cell; this.set = (v: any) => { cell = v; return this; };
  if (c) return this; else return { get: () => cell, set: (v: any) => { cell = v; }, me: this };
}
const a_thisarm = new (Mk_thisarm as any)(1); a_thisarm.set(new Aa()); const b_thisarm = new (Mk_thisarm as any)(0); b_thisarm.set(new Bb());
const c_thisarm = new (Mk_thisarm as any)(1); c_thisarm.set(new Cc());"#,
        &[
            ("a_thisarm.get()", "Aa", ""),
            ("b_thisarm.get()", "Bb", ""),
            ("b_thisarm.me.get()", "Bb", ""),
            ("c_thisarm.get()", "Cc", ""),
        ],
    ),
    (
        "deadarm",
        r#"function out_deadarm(): any { return new Cc(); }
function mk_deadarm(c: any): any {
  let cell: any; let fn: any = null;
  if (c === 99) fn = () => cell;
  if (fn === null) fn = out_deadarm;
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
const a_deadarm = mk_deadarm(1); a_deadarm.set(new Aa()); const b_deadarm = mk_deadarm(2); b_deadarm.set(new Bb());"#,
        &[
            ("a_deadarm.get()", "Bb", ""),
            ("b_deadarm.get()", "Bb", ""),
            ("a_deadarm()", "Cc", ""),
        ],
    ),
    (
        "loop",
        r#"function mk_loop(n: any): any {
  let cell: any; const fns: any[] = []; let fn: any;
  for (let i = 0; i < n; i++) { if (i % 2) fn = () => cell; else fn = () => { const v = cell; return v; }; fns.push(fn); }
  fn.set = (v: any) => { cell = v; return fn; }; fn.all = fns; return fn;
}
const a_loop = mk_loop(3).set(new Aa()); const b_loop = mk_loop(2).set(new Bb());"#,
        &[
            ("a_loop()", "Aa", "Bb"),
            ("a_loop.all[0]()", "Aa", ""),
            ("b_loop.all[1]()", "Bb", ""),
            ("b_loop()", "Bb", "Aa"),
        ],
    ),
    (
        "kept",
        r#"const list_kept: any[] = [];
function mk_kept(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => cell;
  list_kept.push(fn); list_kept.push((v: any) => { cell = v; }); return fn;
}
const a_kept = mk_kept(1); const b_kept = mk_kept(0); list_kept[1](new Aa()); list_kept[3](new Bb());"#,
        &[
            ("a_kept()", "Aa", ""),
            ("b_kept()", "Bb", ""),
            ("list_kept[0]()", "Aa", ""),
            ("list_kept[2]()", "Bb", ""),
        ],
    ),
    (
        "recursion",
        r#"function mk_recursion(n: any): any {
  let cell: any; let fn: any; let inner: any = null;
  if (n > 0) { inner = mk_recursion(n - 1); fn = () => cell; } else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; fn.inner = inner; return fn;
}
const a_recursion = mk_recursion(2); a_recursion.set(new Aa()); a_recursion.inner.set(new Bb()); a_recursion.inner.inner.set(new Cc());
const b_recursion = mk_recursion(1); b_recursion.inner.set(new Aa());"#,
        &[
            ("a_recursion()", "Aa", ""),
            ("a_recursion.inner()", "Bb", ""),
            ("a_recursion.inner.inner()", "Cc", ""),
            ("b_recursion()", "", ""),
            ("b_recursion.inner()", "Aa", ""),
        ],
    ),
    (
        "generator",
        r#"function* gen_generator(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => cell;
  const v = yield fn; cell = v; yield fn; return fn;
}
const ga_generator = gen_generator(1); const a_generator = ga_generator.next().value; ga_generator.next(new Aa());
const gb_generator = gen_generator(0); const b_generator = gb_generator.next().value; gb_generator.next(new Bb());"#,
        &[("a_generator()", "Aa", ""), ("b_generator()", "Bb", "")],
    ),
    (
        "async",
        r#"async function am_async(c: any): Promise<any> {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => cell;
  fn.set = (v: any) => { cell = v; return fn; }; await null; return fn;
}
let a_async: any, b_async: any;
const pa_async = am_async(1).then((f: any) => { a_async = f.set(new Aa()); }); const pb_async = am_async(0).then((f: any) => { b_async = f.set(new Bb()); });"#,
        &[("a_async()", "Aa", ""), ("b_async()", "Bb", "")],
    ),
    (
        "sharedouter",
        r#"function outer_sharedouter(): any {
  let shared: any;
  function mkA(c: any): any { let fn: any; if (c) fn = () => shared; else fn = () => shared; fn.set = (v: any) => { shared = v; return fn; }; return fn; }
  function mkB(c: any): any { let own: any; let fn: any; if (c) fn = () => own ?? shared; else fn = () => shared; fn.set = (v: any) => { own = v; return fn; }; return fn; }
  return { mkA, mkB };
}
const o_sharedouter = outer_sharedouter(); const a_sharedouter = o_sharedouter.mkA(1); const b_sharedouter = o_sharedouter.mkA(0); a_sharedouter.set(new Aa());
const c_sharedouter = o_sharedouter.mkB(1); const d_sharedouter = o_sharedouter.mkB(1).set(new Bb()); const o2_sharedouter = outer_sharedouter(); const e_sharedouter = o2_sharedouter.mkA(1);"#,
        &[
            ("b_sharedouter()", "Aa", ""),
            ("c_sharedouter()", "Aa", ""),
            ("d_sharedouter()", "Bb", ""),
            ("e_sharedouter()", "", ""),
        ],
    ),
    (
        "sharedmodule",
        r#"let sh_sharedmodule: any;
function mk_sharedmodule(c: any): any { let fn: any; if (c) fn = () => sh_sharedmodule; else fn = () => sh_sharedmodule; fn.set = (v: any) => { sh_sharedmodule = v; return fn; }; return fn; }
const a_sharedmodule = mk_sharedmodule(1).set(new Aa()); const b_sharedmodule = mk_sharedmodule(0);"#,
        &[
            ("b_sharedmodule()", "Aa", ""),
            ("a_sharedmodule()", "Aa", ""),
        ],
    ),
    (
        "tryfinally",
        r#"function mk_tryfinally(c: any): any {
  let cell: any; let fn: any;
  try { if (c === 1) throw new Error("x"); if (c === 0) fn = () => cell; } catch (e) { fn = () => { const v = cell; return v; }; } finally { if (!fn) fn = () => cell; }
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
function mkf_tryfinally(c: any): any {
  let cell: any; const get = () => cell; const set = (v: any) => { cell = v; return get; };
  try { if (c) return set; return get; } finally { if (c === 2) cell = new Cc(); }
}
const a_tryfinally = mk_tryfinally(0).set(new Aa()); const b_tryfinally = mk_tryfinally(1).set(new Bb()); const c_tryfinally = mk_tryfinally(2).set(new Cc());
const d_tryfinally = mkf_tryfinally(1)(new Aa()); const e_tryfinally = mkf_tryfinally(2)(new Bb()); const f_tryfinally = mkf_tryfinally(0); const g_tryfinally = mkf_tryfinally(2);"#,
        &[
            ("a_tryfinally()", "Aa", "Bb Cc"),
            ("b_tryfinally()", "Bb", "Aa Cc"),
            ("c_tryfinally()", "Cc", "Aa Bb"),
            ("d_tryfinally()", "Aa", ""),
            ("e_tryfinally()", "Bb", ""),
            ("f_tryfinally()", "", ""),
            ("g_tryfinally(undefined)()", "", ""),
        ],
    ),
    (
        "ternary",
        r#"function mk_ternary(c: any): any {
  let cell: any; const fn: any = c ? () => cell : () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_ternary = mk_ternary(1).set(new Aa()); const b_ternary = mk_ternary(0).set(new Bb());"#,
        &[("a_ternary()", "Aa", "Bb"), ("b_ternary()", "Bb", "Aa")],
    ),
    (
        "andor",
        r#"function mk_andor(c: any): any {
  let cell: any; const fn: any = (c && (() => cell)) || (() => { const v = cell; return v; });
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_andor = mk_andor(1).set(new Aa()); const b_andor = mk_andor(0).set(new Bb());"#,
        &[("a_andor()", "Aa", "Bb"), ("b_andor()", "Bb", "Aa")],
    ),
    (
        "nullish",
        r#"const given_nullish: any = () => new Cc();
function mk_nullish(p: any): any {
  let cell: any; const fn: any = p ?? (() => cell);
  fn.set = (v: any) => { cell = v; return fn; }; fn.get = () => cell; return fn;
}
const a_nullish = mk_nullish(null).set(new Aa()); const b_nullish = mk_nullish(undefined).set(new Bb()); const c_nullish = mk_nullish(given_nullish).set(new Aa()); const d_nullish = mk_nullish(given_nullish);"#,
        &[
            ("a_nullish()", "Aa", "Bb"),
            ("b_nullish()", "Bb", "Aa"),
            ("c_nullish()", "Cc", ""),
            ("c_nullish.get()", "", ""),
            ("a_nullish.get()", "Aa", "Bb"),
        ],
    ),
    (
        "switch",
        r#"function mk_switch(c: any): any {
  let cell: any; let fn: any;
  switch (c) { case 0: fn = () => cell; break; case 1: fn = () => { const v = cell; return v; }; break; default: fn = () => cell; }
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_switch = mk_switch(0).set(new Aa()); const b_switch = mk_switch(1).set(new Bb()); const c_switch = mk_switch(5).set(new Cc());"#,
        &[
            ("a_switch()", "Aa", "Bb Cc"),
            ("b_switch()", "Bb", "Aa Cc"),
            ("c_switch()", "Cc", "Aa Bb"),
        ],
    ),
    (
        "onesite",
        r#"function mk_onesite(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const all_onesite: any[] = []; for (let i = 0; i < 3; i++) all_onesite.push(mk_onesite(i));
all_onesite[0].set(new Aa()); all_onesite[2].set(new Bb());"#,
        &[
            ("all_onesite[0]()", "Aa", ""),
            ("all_onesite[1]()", "", ""),
            ("all_onesite[2]()", "Bb", ""),
        ],
    ),
    (
        "inside",
        r#"function mk_inside(c: any): any {
  let cell: any; let fn: any;
  if (c) fn = () => cell; else fn = () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
function use_inside(x: any, y: any): any { const p = mk_inside(1); const q = mk_inside(0); p.set(x); q.set(y); return [p, q]; }
const r_inside = use_inside(new Aa(), new Bb()); const t_inside = use_inside(new Cc(), new Aa());"#,
        &[
            ("r_inside[0]()", "Aa", ""),
            ("r_inside[1]()", "Bb", ""),
            ("t_inside[0]()", "Cc", ""),
            ("t_inside[1]()", "Aa", ""),
        ],
    ),
    (
        "afterloop",
        r#"function mk_afterloop(n: any): any {
  let cell: any; let fn: any; let i = 0;
  while (i < n) i++;
  if (i) fn = () => cell; else fn = () => { const v = cell; return v; };
  fn.set = (v: any) => { cell = v; return fn; }; return fn;
}
const a_afterloop = mk_afterloop(2).set(new Aa()); const b_afterloop = mk_afterloop(0).set(new Bb());"#,
        &[("a_afterloop()", "Aa", "Bb"), ("b_afterloop()", "Bb", "Aa")],
    ),
];

/// What `read` holds in `src`: (unknown, the receivers of `.q`).
fn held(src: &str, read: &str, sabotage: Option<&str>) -> (bool, Vec<String>) {
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    let pf = facts_with(&format!("{CLASSES}\n{src}\n({read}).q;"), cfg);
    let s = site(&pf, "q");
    (s.top, s.receivers.iter().map(|n| n.to_string()).collect())
}

/// More cells only where each run makes its own closure: a closure from
/// outside the run (a module's, a parameter, `this`), a variable of an
/// outer frame, a closure kept in a list, one site run many times. Every
/// read holds what the program gives it when run, and the runs that are
/// apart stay apart.
#[test]
fn a_maker_with_arms_keeps_what_its_runs_share() {
    let mut wrong = Vec::new();
    for (name, src, reads) in ATTACKS {
        for (read, has, nots) in *reads {
            let (top, r) = held(src, read, None);
            if !has.is_empty() && !top && !r.iter().any(|n| n.contains(has)) {
                wrong.push(format!("{name} {read}: no {has} in {r:?}"));
            }
            for n in nots.split_whitespace() {
                if top || r.iter().any(|x| x.contains(n)) {
                    wrong.push(format!("{name} {read}: {n} in {r:?} top={top}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn without_the_arm_copies_the_runs_share_the_cell() {
    let (_, src, _) = ATTACKS.iter().find(|a| a.0 == "arms").unwrap();
    let (top, r) = held(src, "a_arms()", Some("armcopy"));
    assert!(top || r.iter().any(|n| n.contains("Bb")), "{r:?}");
    let (top, r) = held(src, "a_arms()", None);
    assert!(!top && !r.iter().any(|n| n.contains("Bb")), "{r:?}");
}
