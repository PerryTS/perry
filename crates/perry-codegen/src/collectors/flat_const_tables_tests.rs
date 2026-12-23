//! Which constant tables are read flat: every read proven in range, no other
//! use of the array or of a row.

use super::{flat_const_tables, Range};

/// The names of the flat tables of `source`; `facts` names locals with a
/// whole-program interval.
fn flat_with(source: &str, facts: &[(&str, Range)]) -> Vec<String> {
    let source = source.to_string();
    let facts: Vec<(String, Range)> = facts.iter().map(|(n, r)| (n.to_string(), *r)).collect();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&source, "flat.ts", &mut cache).unwrap();
            let m = perry_hir::lower_module(&parsed.module, "flat", "flat.ts").unwrap();
            let mut names = std::collections::HashMap::new();
            let mut intervals = std::collections::HashMap::new();
            let mut add = |id: u32, name: &str| {
                names.insert(id, name.to_string());
                if let Some((_, range)) = facts.iter().find(|(n, _)| n == name) {
                    intervals.insert(id, *range);
                }
            };
            perry_hir::tdz_check::for_each_module_stmt_list(&m, &mut |list| {
                for stmt in list {
                    if let perry_hir::Stmt::Let { id, name, .. } = stmt {
                        add(*id, name);
                    }
                }
            });
            for param in m.functions.iter().flat_map(|f| &f.params) {
                add(param.id, &param.name);
            }
            let entry: Vec<&perry_hir::Stmt> = m.init.iter().collect();
            flat_const_tables(&m, &entry, &|id| intervals.get(&id).copied())
                .iter()
                .map(|t| names[&t.id].clone())
                .collect()
        })
        .unwrap()
        .join()
        .unwrap()
}

fn is_flat(body: &str) -> bool {
    let source = format!("const t = [[1, 2, 3], [4, 5, 6]];\n{body}");
    !flat_with(&source, &[]).is_empty()
}

#[test]
fn a_read_with_both_keys_in_range_keeps_the_table_flat() {
    for body in [
        "function f() { return t[1][2]; }",
        "function f(i, j) { return t[i & 1][j & 1]; }",
        "function f(i) { return t[i >>> 31][0]; }",
        "function f() { let s = 0; for (let i = 0; i < 2; i++) for (let j = 0; j < 3; j++) s += t[i][j]; return s; }",
        "function f() { let s = 0; for (let i = -1; i <= 0; i++) for (let j = 2; j >= 0; j--) s += t[i + 1][j]; return s; }",
        "const R = 1; function f() { let s = 0; for (let i = -R; i < R; i++) s += t[i + R][0]; return s; }",
        "function f() { let s = 0; for (let i = 0; i < 9; i++) s += t[i % 2][i % 3]; return s; }",
        "function f() { let s = 0; for (let i = 0; i < 2; i++) { const r = t[i]; for (let j = 0; j < 3; j++) s += r[j]; } return s; }",
        "function f(k) { switch (k) { case 0: const r = t[1]; if (k === 0) { return r[0]; } return r[1]; } }",
    ] {
        assert!(is_flat(body), "{body}");
    }
}

#[test]
fn a_read_without_a_range_proof_takes_the_ordinary_read() {
    for body in [
        "function f() { return t[0][3]; }",
        "function f() { return t[2][0]; }",
        "function f() { return t[0][-1]; }",
        "function f() { return t[0][0.5]; }",
        "function f() { return t[0]['1']; }",
        "function f() { return t[0]['length']; }",
        "function f(i, j) { return t[i][j]; }",
        "function f(i) { return t[1][i | 0]; }",
        "function f(i) { return t[i & 3][0]; }",
        "function f() { let s = 0; for (let j = 0; j <= 3; j++) s += t[0][j]; return s; }",
        "function f(n) { let s = 0; for (let j = 0; j < n; j++) s += t[0][j]; return s; }",
        "function f() { let s = 0; for (let j = 0; j < 3; j++) { s += t[0][j]; j++; s += t[0][j]; } return s; }",
        "function f() { let s = 0; for (let j = 0; j < 3; j++) { const g = () => { j += 5; }; g(); s += t[0][j]; } return s; }",
        "function f(i) { const r = t[i]; return r[0]; }",
        "function f(j) { const r = t[1]; return r[j]; }",
        // The declaration of the row did not run before the read.
        "function f(k) { switch (k) { case 0: const r = t[1]; return r[0]; case 1: return r[1]; } }",
        // One unproven read is enough.
        "function f(j) { return t[0][0] + t[0][j]; }",
    ] {
        assert!(!is_flat(body), "{body}");
    }
}

#[test]
fn any_other_use_of_the_array_or_a_row_keeps_the_heap_array() {
    for body in [
        "function f() { return t[0]; }",
        "function f() { return t[0] === undefined; }",
        "function f() { return t[0]?.[1]; }",
        "function f() { return t.length; }",
        "function f() { const r = t[0]; return r; }",
        "function f() { const r = t[0]; return () => r[1]; }",
        "function f() { const r = t[0]; r[1] = 9; return r[1]; }",
        "const r = t[0]; function f() { return r[1]; }",
        "t[0][1] = 9; function f() { return t[0][1]; }",
        "t[0][1]++; function f() { return t[0][1]; }",
        "delete t[0][1]; function f() { return t[0][1]; }",
        "t.push([7, 8, 9]); function f() { return t[0][1]; }",
        "t.pop(); function f() { return t[1][1]; }",
        "t[0].fill(9); function f() { return t[0][1]; }",
        "t[0]['fill'](9); function f() { return t[0][1]; }",
        "function g(k) { t[0][k](9); } function f() { return t[0][1]; }",
        "function g(x = t) { x[0][1] = 9; } function f() { return t[0][1]; }",
        "const g = (x = t[0]) => { x[1] = 9; }; function f() { return t[0][1]; }",
        "class K { static s = t[0]; } function f() { return t[0][1]; }",
        "class K { static g() { t[0][1] = 9; } } function f() { return t[0][1]; }",
        "class K { get g() { return t[0]; } } function f() { return t[0][1]; }",
        "class K { set g(v) { t[0][1] = v; } } function f() { return t[0][1]; }",
        "class K { p = t; } function f() { return t[0][1]; }",
        "export { t }; function f() { return t[0][1]; }",
        "export { t as u }; function f() { return t[0][1]; }",
        "export default t; function f() { return t[0][1]; }",
    ] {
        assert!(!is_flat(body), "{body}");
    }
    assert!(flat_with("export const t = [[1, 2], [3, 4]]; t[0][1];", &[]).is_empty());
}

#[test]
fn a_whole_program_interval_proves_a_key() {
    let source = "const t = [[1, 2, 3], [4, 5, 6]]; function f(i, j) { return t[i][j]; }";
    assert_eq!(flat_with(source, &[("i", (0, 1)), ("j", (0, 2))]), ["t"]);
    assert!(flat_with(source, &[("i", (0, 1)), ("j", (0, 3))]).is_empty());
    assert!(flat_with(source, &[("i", (-1, 1)), ("j", (0, 2))]).is_empty());
    assert!(flat_with(source, &[("j", (0, 2))]).is_empty());
}

#[test]
fn only_rectangular_int32_tables_qualify() {
    for table in [
        "[[1, 2], [3]]",
        "[[1, 2.5], [3, 4]]",
        "[[1, 2], [3, 3000000000]]",
        "[[1, 2], [3, -0]]",
        "[[1, 2], 3]",
        "[1, 2]",
        "[[[1, 2]]]",
        "[['a', 'b'], ['c', 'd']]",
        "[[], []]",
    ] {
        let source = format!("const t = {table}; function f() {{ return t[0][0]; }}");
        assert!(flat_with(&source, &[]).is_empty(), "{table}");
    }
    let source = "const t = [[-1, 2], [3, -2147483648]]; function f() { return t[1][1]; }";
    assert_eq!(flat_with(source, &[]), ["t"]);
}

/// A row slot holds the row only once the declaration ran: a read flat through
/// it needs the declaration earlier in an enclosing statement list. (A read
/// written before its declaration in the same function is lowered to a throw,
/// so it is no read at all; `constant_table_scopes.ts` covers those.)
#[test]
fn a_row_read_without_its_declaration_before_it_keeps_the_heap_array() {
    for body in [
        "function f(k) { switch (k) { case 0: const r = t[1]; case 1: return r[1]; } }",
        "function f() { const g = () => r[0]; const r = t[1]; return g(); }",
        "function f() { const r = t[1]; return () => r[0]; }",
        "function f() { const r = t[1]; return class { m() { return r[0]; } }; }",
        "function f(k) { if (k) { var r = t[1]; } return r[1]; }",
        "function f() { var r = t[1]; return r[1]; }",
        "function f() { let r = t[1]; r = [7]; return r[0]; }",
    ] {
        assert!(!is_flat(body), "{body}");
    }
    for body in [
        "function f(k) { a: { if (k) break a; const r = t[1]; return r[1]; } }",
        "function f(k) { a: for (;;) { for (;;) { if (k) continue a; const r = t[1]; return r[1]; } } }",
        "function f(k) { try { k(); const r = t[1]; return r[1]; } catch { const r = t[0]; return r[0]; } finally { const r = t[1]; r[2]; } }",
    ] {
        assert!(is_flat(body), "{body}");
    }
}
