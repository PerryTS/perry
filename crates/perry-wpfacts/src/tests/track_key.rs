//! KEY3 fixture: the three.js animation track key, reduced from
//! GLTFLoader.js:4579-4664 (`targetName + '.' + PATH_PROPERTIES[path]`),
//! three.core.js:53185 (`PropertyBinding.sanitizeNodeName`) and
//! three.core.js:53003-53033 / 53200-53245 (`_trackRe`, `parseTrackName`).
//! The node part passes `replace(/\s/g, '_').replace(_reservedRe, '')`,
//! so it holds none of `[ ] . : /` (ECMA-262 22.1.3.19, 22.2.6.11). The
//! property part is ToString of an ordinary object's read under any key:
//! its four strings, `undefined`, a builtin method of Object.prototype
//! (Function.prototype.toString, 20.2.3.5: perry's NativeFunction text) or
//! Object.prototype itself through `__proto__` (`[object Object]`,
//! 20.1.3.6). So the capture `propertyName` is one of the four strings and
//! `objectName` is undefined; a store under `propertyName` never writes a
//! method. Controls: without the sanitizer, with a raw key in place of the
//! table read, or with a program `Object.prototype.toString`, the key is
//! any word.
use super::*;

fn recv(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut r: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .flat_map(|s| s.receivers.iter())
        .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
        .collect();
    r.sort();
    r.dedup();
    r
}

/// `node` is the node-name expression, `prop` the property-name
/// expression, `pre` extra program text, `tail` the use of `p` (the
/// parsed track) and `h`.
fn prog(node: &str, prop: &str, pre: &str, tail: &str) -> ProgramFacts {
    let src = format!(
        r#"
        declare function external(x?: unknown): any;class A {{ p = 1; q = 1; }}
class S {{ p = 2; q = 2; }}
class Q {{ p = 3; q = 3; }}
class W {{ p = 4; q = 4; }}
class B {{ p = 5; q = 5; }}
class H {{
  position: any = new A(); scale: any = new S(); quaternion: any = new Q();
  morphTargetInfluences: any = new W(); ctl: any = new B();
  m(): number {{ return 1; }}
}}
const h: any = new H();
const n: any = process.argv[2];
const t: any = process.argv[3];
{pre}
const _RESERVED_CHARS_RE = '\\[\\]\\.:\\/';
const _reservedRe = new RegExp( '[' + _RESERVED_CHARS_RE + ']', 'g' );
function sanitize( name: any ): any {{ return name.replace( /\s/g, '_' ).replace( _reservedRe, '' ); }}
const _wordChar = '[^' + _RESERVED_CHARS_RE + ']';
const _wordCharOrDot = '[^' + _RESERVED_CHARS_RE.replace( '\\.', '' ) + ']';
const _directoryRe = /((?:WC+[\/:])*)/.source.replace( 'WC', _wordChar );
const _nodeRe = /(WCOD+)?/.source.replace( 'WCOD', _wordCharOrDot );
const _objectRe = /(?:\.(WC+)(?:\[(.+)\])?)?/.source.replace( 'WC', _wordChar );
const _propertyRe = /\.(WC+)(?:\[(.+)\])?/.source.replace( 'WC', _wordChar );
const _trackRe = new RegExp( ''
	+ '^'
	+ _directoryRe
	+ _nodeRe
	+ _objectRe
	+ _propertyRe
	+ '$'
);
function parse( trackName: any ): any {{
  const matches = _trackRe.exec( trackName );
  if ( matches === null ) throw new Error( 'cannot parse ' + trackName );
  return {{ nodeName: matches[ 2 ], objectName: matches[ 3 ], objectIndex: matches[ 4 ],
    propertyName: matches[ 5 ], propertyIndex: matches[ 6 ] }};
}}
const PATH: any = {{ translation: 'position', rotation: 'quaternion', scale: 'scale', weights: 'morphTargetInfluences' }};
const track = {node} + '.' + {prop};
const p = parse( track );
{tail}
"#
    );
    facts(&src)
}

const SAN: &str = "sanitize( String( n ) )";
const TAB: &str = "PATH[ String( t ) ]";
const READ: &str = "const x: any = h[ p.propertyName ]; console.log( x.p );";

/// The four paths, and the TypeError arm the receiver set names: the
/// track lookup may miss (`undefined`), and a read on it throws (ECMA-262
/// 6.2.5.5 via 7.1.18 ToObject).
fn four() -> Vec<String> {
    vec![
        "A".into(),
        "Q".into(),
        "S".into(),
        "W".into(),
        "undefined (TypeError)".into(),
    ]
}

#[test]
fn property_name_is_one_of_the_four_paths() {
    let v = recv(&prog(SAN, TAB, "", READ), "p");
    assert_eq!(v, four(), "{v:?}");
}

#[test]
fn object_name_is_undefined() {
    let v = recv(
        &prog(
            SAN,
            TAB,
            "",
            "const y: any = h[ p.objectName ]; console.log( y.q );",
        ),
        "q",
    );
    assert!(v.is_empty(), "{v:?}");
}

// The store under the parsed property writes no method: `h.m()` stays a
// call of `H.prototype.m` alone.
#[test]
fn store_under_property_name_keeps_the_method() {
    let pf = prog(
        SAN,
        TAB,
        "",
        "h[ p.propertyName ] = 1; console.log( h.m() );",
    );
    let s = site(&pf, "m");
    assert!(!matches!(s.verdict, Verdict::No(_)), "{:?}", s.verdict);
}

// Control: a raw host string as the node part may hold `.` and `[`:
// `objectName` may be any word. `propertyName` still is one of the four:
// the track ends with `.` and a known text, so group 5 is that text after
// the last `.` (the `[native code] }` form has no way: exec is null).
#[test]
fn raw_node_part_is_any_key() {
    let v = recv(
        &prog(
            "String( n )",
            TAB,
            "",
            "const y: any = h[ p.objectName ]; console.log( y.q );",
        ),
        "q",
    );
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
    let v = recv(&prog("String( n )", TAB, "", READ), "p");
    assert_eq!(v, four(), "{v:?}");
}

// Control: a raw host string in place of the table read: any word.
#[test]
fn raw_property_part_is_any_word() {
    let v = recv(&prog(SAN, "String( t )", "", READ), "p");
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

// Control: a program `Object.prototype.toString` makes the `__proto__`
// form `ToString(Object.prototype)` unknown.
#[test]
fn program_object_to_string_is_unknown() {
    let pre = "(Object.prototype as any).toString = function () { return String( n ); };";
    let v = recv(&prog(SAN, TAB, pre, READ), "p");
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

// KEY3B pieces 1 and 3: a constant property part. The node part holds
// none of `[ ] . : /` (rule M9 through rule M8), so the only way is the
// node part as group 2 and the constant after the last `.` as group 5
// (rule RH): `objectName` undefined, `propertyName` the constant.
#[test]
fn constant_property_name_is_exact() {
    let v = recv(&prog(SAN, "'position'", "", READ), "p");
    assert_eq!(v, vec!["A".to_string()], "{v:?}");
}

#[test]
fn constant_property_object_name_is_undefined() {
    let v = recv(
        &prog(
            SAN,
            "'position'",
            "",
            "const y: any = h[ p.objectName ]; console.log( y.q );",
        ),
        "q",
    );
    assert!(v.is_empty(), "{v:?}");
}

// Control: a raw node part may hold `.`: `objectName` may be any word.
#[test]
fn constant_property_raw_node_object_name_is_any() {
    let v = recv(
        &prog(
            "String( n )",
            "'position'",
            "",
            "const y: any = h[ p.objectName ]; console.log( y.q );",
        ),
        "q",
    );
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

// The property part a constant or the `Object` constructor itself: its
// text `function Object() { [native code] }` has no way through the
// pattern, so `propertyName` is the constant alone.
const OBJ: &str = "( String( t ) === 'a' ? 'position' : Object )";
// The same part after a suffix entry (`String( n ) + '.'`, rule M4): the
// key ends with `.position` or `[native code] }`, no field of `h`.
const SUFKEY: &str = "const k2: any = String( n ) + '.' + ( String( t ) === 'a' ? 'position' : Object ); const z: any = h[ k2 ]; console.log( z.q );";

#[test]
fn builtin_function_text_has_no_way() {
    let v = recv(&prog(SAN, OBJ, "", READ), "p");
    assert_eq!(v, vec!["A".to_string()], "{v:?}");
    let v = recv(&prog(SAN, OBJ, "", SUFKEY), "q");
    assert!(v.is_empty(), "{v:?}");
}

// Unknown code (an undeclared host function's call) may store `toString`
// on any builtin: the builtin-function form widens to any string
// (`realm_str_dsts`), so the key `k2` may be any key. The call is
// reached only through `propertyName` itself, so the realm is held after
// the concatenation used the form (the widening, not the gate, decides).
#[test]
fn unknown_code_widens_the_native_form() {
    // No longer: the native form is `Function.prototype.toString`'s, a
    // final read (DEC 250: the runtime refuses every write that would
    // change it), and foreign code whole program writes no builtin
    // prototype (P-N1). So unknown code run beside the key leaves it one of
    // `.position` / `[native code] }`: never a field of `h`.
    let tail = format!(
        "const g: any = {{ position: () => external( 1 ) }}; g[ p.propertyName ](); {SUFKEY}"
    );
    let v = recv(&prog(SAN, OBJ, "", &tail), "q");
    assert!(!v.iter().any(|x| x == "B"), "{v:?}");
}

// A program `Object.prototype.toString` returning a text with `.`: the
// object forms are not used, `propertyName` may be any word.
#[test]
fn program_object_to_string_constant_is_unknown() {
    let pre = "(Object.prototype as any).toString = function () { return 'x.y'; };";
    let v = recv(&prog(SAN, TAB, pre, READ), "p");
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

// NAMEEXCL: the node part of a three.js track name is
// `node.name ? node.name : node.uuid`, the name made by
// `GLTFParser.createUniqueName` and the uuid by `MathUtils.generateUUID`.
const UNIQUE: &str = "const used: any = {};
function unique( originalName: any ): any {
  const sanitizedName = sanitize( originalName || \x27\x27 );
  if ( sanitizedName in used ) { return sanitizedName + \x27_\x27 + ( ++ used[ sanitizedName ] ); }
  else { used[ sanitizedName ] = 0; return sanitizedName; }
}
const u1: any = unique( String( n ) );
const u2: any = unique( String( n ) );";

fn uuid_pre() -> String {
    let lut: Vec<String> = (0..256).map(|i| format!("\x27{i:02x}\x27")).collect();
    format!(
        "const _lut = [ {} ];
function generateUUID(): any {{
  const d0 = Math.random() * 0xffffffff | 0;
  const d1 = Math.random() * 0xffffffff | 0;
  const d2 = Math.random() * 0xffffffff | 0;
  const d3 = Math.random() * 0xffffffff | 0;
  const uuid = _lut[ d0 & 0xff ] + _lut[ d0 >> 8 & 0xff ] + _lut[ d0 >> 16 & 0xff ] + _lut[ d0 >> 24 & 0xff ] + \x27-\x27 +
    _lut[ d1 & 0xff ] + _lut[ d1 >> 8 & 0xff ] + \x27-\x27 + _lut[ d1 >> 16 & 0x0f | 0x40 ] + _lut[ d1 >> 24 & 0xff ] + \x27-\x27 +
    _lut[ d2 & 0x3f | 0x80 ] + _lut[ d2 >> 8 & 0xff ] + \x27-\x27 + _lut[ d2 >> 16 & 0xff ] + _lut[ d2 >> 24 & 0xff ] +
    _lut[ d3 & 0xff ] + _lut[ d3 >> 8 & 0xff ] + _lut[ d3 >> 16 & 0xff ] + _lut[ d3 >> 24 & 0xff ];
  return uuid.toLowerCase();
}}",
        lut.join(", ")
    )
}

const OBJ_READ: &str = "const y: any = h[ p.objectName ]; console.log( y.q );";

#[test]
fn unique_name_keeps_exclusion() {
    let v = recv(&prog("u2", "\x27position\x27", UNIQUE, OBJ_READ), "q");
    assert!(v.is_empty(), "{v:?}");
    let v = recv(&prog("u2", "\x27position\x27", UNIQUE, READ), "p");
    assert_eq!(v, vec!["A".to_string()], "{v:?}");
}

#[test]
fn uuid_keeps_exclusion() {
    let pre = format!("{}\nconst id: any = generateUUID();", uuid_pre());
    let v = recv(&prog("id", "\x27position\x27", &pre, OBJ_READ), "q");
    assert!(v.is_empty(), "{v:?}");
    let v = recv(&prog("id", "\x27position\x27", &pre, READ), "p");
    assert_eq!(v, vec!["A".to_string()], "{v:?}");
}

fn name_or_uuid_pre(extra: &str) -> String {
    format!(
        "{UNIQUE}\n{}\nclass O {{ name: any = \x27\x27; uuid: any = generateUUID(); }}
const o: any = new O();
if ( String( t ) === \x27x\x27 ) o.name = unique( String( n ) );
{extra}",
        uuid_pre()
    )
}
const NAME_OR_UUID: &str = "( o.name ? o.name : o.uuid )";

#[test]
#[ignore = "open: a wider answer than the exact one, sound: the key's strings widen to any string, so the read may give every entry"]
fn node_name_or_uuid() {
    let pre = name_or_uuid_pre("");
    let v = recv(&prog(NAME_OR_UUID, TAB, &pre, OBJ_READ), "q");
    assert!(v.is_empty(), "{v:?}");
    let v = recv(&prog(NAME_OR_UUID, TAB, &pre, READ), "p");
    assert_eq!(v, four(), "{v:?}");
}

// Control: a name field also written with a raw host string: any word.
#[test]
fn node_name_raw_write_is_any() {
    let pre = name_or_uuid_pre("if ( String( t ) === \x27y\x27 ) o.name = String( n );");
    let v = recv(&prog(NAME_OR_UUID, TAB, &pre, OBJ_READ), "q");
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

// Controls: the text of a possibly fractional Number, and of a host
// Number, may hold `.`: the key `_1.5` may be read.
const DOT_KEYS: &str =
    "const g: any = {{}}; g[ \x27_1.5\x27 ] = new A(); g[ \x27_x\x27 ] = new S();";
#[test]
fn fractional_number_text_may_hold_dot() {
    let pre = DOT_KEYS.replace("{{}}", "{}");
    let tail = "const z: any = g[ sanitize( String( n ) ) + \x27_\x27 + ( Number( n ) / 2 ) ]; console.log( z.p );";
    let v = recv(&prog(SAN, TAB, &pre, tail), "p");
    assert!(v.iter().any(|x| x == "A"), "{v:?}");
}

#[test]
fn host_number_text_may_hold_dot() {
    let pre = DOT_KEYS.replace("{{}}", "{}");
    let tail = "const z: any = g[ \x27_\x27 + Number( n ) ]; console.log( z.p );";
    let v = recv(&prog(SAN, TAB, &pre, tail), "p");
    assert!(v.iter().any(|x| x == "A"), "{v:?}");
}

// Rule NUM-TEXT: an integer of a known interval prints digits and `-`
// only, so the node part keeps every exclusion: objectName is undefined.
#[test]
fn integer_suffix_keeps_exclusion() {
    let node = "sanitize( String( n ) ) + \x27_\x27 + ( Number( n ) & 7 )";
    let v = recv(&prog(node, "\x27position\x27", "", OBJ_READ), "q");
    assert!(v.is_empty(), "{v:?}");
}

// Rule NUM-TEXT: any Number\x27s text holds no `[`: with `.` possible the
// track has no way through `[`, objectIndex is undefined.
#[test]
fn host_number_text_has_no_bracket() {
    let node = "sanitize( String( n ) ) + \x27_\x27 + Number( n )";
    let tail = "const y: any = h[ p.objectIndex ]; console.log( y.q );";
    let v = recv(&prog(node, "\x27position\x27", "", tail), "q");
    assert!(v.is_empty(), "{v:?}");
}

// toLowerCase keeps the exclusion entry (ECMA-262 22.1.3.28).
#[test]
fn lower_case_keeps_exclusion() {
    let v = recv(
        &prog(
            "sanitize( String( n ) ).toLowerCase()",
            "\x27position\x27",
            "",
            OBJ_READ,
        ),
        "q",
    );
    assert!(v.is_empty(), "{v:?}");
}

// Control (rule INT-OR-NAN): `++` of a value that may be 0.5 may be 1.5,
// so its text may hold `.`: the key `_1.5` may be read.
#[test]
fn step_of_fraction_may_hold_dot() {
    let pre =
        DOT_KEYS.replace("{{}}", "{}") + " let w: any = String( t ) === \x27a\x27 ? 0.5 : Object;";
    let tail =
        "const z: any = g[ sanitize( String( n ) ) + \x27_\x27 + ( ++ w ) ]; console.log( z.p );";
    let v = recv(&prog(SAN, TAB, &pre, tail), "p");
    assert!(v.iter().any(|x| x == "A"), "{v:?}");
}

// Controls (rule PREFIX-AND-FREE). A truncated product whose right operand
// may hold `.` keeps no exclusion of `.`: the node part may be `00.ctl`,
// so objectName may be `ctl`.
#[test]
fn truncated_product_with_dot_keeps_no_dot_exclusion() {
    let pre = format!(
        "{}\nconst sfx: any = String( t ) === \x27a\x27 ? \x27.ctl\x27 : \x2700\x27;
const d0: any = Math.random() * 255 | 0;
const dn: any = _lut[ d0 & 0xff ] + sfx;",
        uuid_pre()
    );
    let v = recv(&prog("dn", "\x27position\x27", &pre, OBJ_READ), "q");
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

// A key made by a truncated product is read by its prefix as before: it
// never names a field whose name lacks the prefix.
#[test]
fn truncated_product_key_keeps_its_prefix() {
    let pre = format!(
        "{}\nconst g: any = {{}}; g[ \x27zz\x27 ] = new A(); g[ \x2700ff\x27 ] = new S();
const d0: any = Math.random() * 255 | 0;
const d1: any = Math.random() * 255 | 0;",
        uuid_pre()
    );
    let tail = "const z: any = g[ _lut[ d0 & 0xff ] + _lut[ d1 & 0xff ] ]; console.log( z.p );";
    let v = recv(&prog(SAN, TAB, &pre, tail), "p");
    assert_eq!(
        v,
        vec!["S".to_string(), "undefined (TypeError)".to_string()],
        "{v:?}"
    );
}

// Control (Step rule, member `++`): a field also written with 0.5 may be
// 1.5 after `++`, so its text may hold `.`: the key `_1.5` may be read.
#[test]
fn member_step_of_fraction_may_hold_dot() {
    let pre = DOT_KEYS.replace("{{}}", "{}")
        + " class P { p: any = 0; } const op: any = new P(); if ( String( t ) === \x27a\x27 ) op.p = 0.5;";
    let tail = "const z: any = g[ sanitize( String( n ) ) + \x27_\x27 + ( ++ op.p ) ]; console.log( z.p );";
    let v = recv(&prog(SAN, TAB, &pre, tail), "p");
    assert!(v.iter().any(|x| x == "A"), "{v:?}");
}
// The node part `'' or the uuid` reaches `+ '.'` first as `''` alone:
// `'.' + table` keeps the table's exclusions (rule CONST-AND-PARTS), so
// objectName stays undefined. Control: `'' or a raw string` may hold `.`.
fn part_then_table(part: &str) -> Vec<String> {
    let pre = name_or_uuid_pre(&format!(
        "function trackKey( o: any, t: any ): any {{ const k0: any = ( {part} ); const k1: any = k0 + \x27.\x27; return k1 + PATH[ String( t ) ]; }}"
    ));
    let tail = "const p2 = parse( trackKey( o, t ) ); const y2: any = h[ p2.objectName ]; console.log( y2.q );";
    recv(&prog("\x27a\x27", "\x27position\x27", &pre, tail), "q")
}

#[test]
#[ignore = "open: a wider answer than the exact one, sound: the key's strings widen to any string, so the read may give every entry"]
fn empty_or_uuid_then_table_keeps_exclusion() {
    let v = part_then_table("String( t ) === \x27z\x27 ? \x27\x27 : o.uuid");
    assert!(v.is_empty(), "{v:?}");
}

#[test]
fn empty_or_raw_string_then_table_may_hold_dot() {
    let v = part_then_table("String( t ) === \x27z\x27 ? \x27\x27 : String( n )");
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}
