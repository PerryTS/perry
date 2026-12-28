//! Output: the facts dump (`PERRY_FACTS_DUMP`), the per-module digest, the
//! contract-build claims section, the sabotage control.

use crate::ProgramFacts;
use crate::derive::{TemplateFacts, Verdict};

pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

pub(crate) fn fnv(h: &mut u64, s: &str) {
    for b in s.as_bytes() {
        *h ^= *b as u64;
        *h = h.wrapping_mul(FNV_PRIME);
    }
    *h ^= 0xff;
    *h = h.wrapping_mul(FNV_PRIME);
}

fn b(v: bool) -> u8 {
    v as u8
}

pub(crate) fn template_lines(t: &TemplateFacts) -> Vec<String> {
    let mut v = vec![format!(
        "T {} kind={} class_id={} prefix_stable={} fixed_layout={} adds_keys={} birth=[{}] late=[{}] deleted=[{}] escape=\"{}\" hard=\"{}\" chain=\"{}\" statics=[{}]",
        t.display,
        t.kind,
        t.class_id
            .map(|c| c.to_string())
            .unwrap_or_else(|| "-".into()),
        b(t.prefix_stable),
        b(t.fixed_layout),
        t.adds_keys,
        t.birth_keys.join(","),
        t.late_keys.join(","),
        t.deleted.join(","),
        t.escape.clone().unwrap_or_default(),
        t.hard.clone().unwrap_or_default(),
        t.chain.clone().unwrap_or_default(),
        t.statics.join(","),
    )];
    for f in &t.fields {
        v.push(format!(
            "  F {} slot={} definite={} data={} readonly={} writers={}/{} kind={} fixed_kind={} ta_stable={}",
            crate::model::esc_key(&f.key),
            f.slot.map(|s| s.to_string()).unwrap_or_else(|| "-".into()),
            b(f.definite),
            b(f.data_field),
            b(f.readonly),
            f.writers_ctor,
            f.writers_post,
            f.kind.desc(),
            b(f.kind.fixed()),
            b(f.ta_stable),
        ));
    }
    v
}

fn fact_lines(t: &TemplateFacts) -> Vec<String> {
    let mut v = vec![
        format!(
            "FACT F3 prefix_stable {} = {}",
            t.display,
            b(t.prefix_stable)
        ),
        format!("FACT F3 fixed_layout {} = {}", t.display, b(t.fixed_layout)),
        format!(
            "FACT F3 escape {} = {}",
            t.display,
            b(t.escape.is_some() || t.hard.is_some())
        ),
    ];
    for f in &t.fields {
        v.push(format!(
            "FACT F1 readonly {}.{} = {}",
            t.display,
            crate::model::esc_key(&f.key),
            b(f.readonly)
        ));
        v.push(format!(
            "FACT F1' definite {}.{} = {}",
            t.display,
            crate::model::esc_key(&f.key),
            b(f.definite)
        ));
        v.push(format!(
            "FACT F2 kind {}.{} = {}",
            t.display,
            crate::model::esc_key(&f.key),
            f.kind.desc()
        ));
        v.push(format!(
            "FACT F6 ta_stable {}.{} = {}",
            t.display,
            crate::model::esc_key(&f.key),
            b(f.ta_stable)
        ));
        // DESIGN-p4l1 §3.1: a field the facts give `Arr` gets a line;
        // I32 at rest: a Number field's F64/I32 gets one too.
        if f.rep != crate::bindings::Rep::Boxed {
            v.push(format!(
                "FACT FR rep {}.{} = {}",
                t.display,
                crate::model::esc_key(&f.key),
                f.rep.name()
            ));
        }
    }
    v
}

pub fn dump_text(pf: &ProgramFacts) -> String {
    let s = &pf.stats;
    let mut out = String::new();
    out.push_str("# wpfacts v1\n");
    out.push_str(&format!(
        "# PERRY_BS3_OWNER={}\n",
        u8::from(perry_hir::bs3_owner())
    ));
    out.push_str(&format!(
        "# dynamic_code_reach {:?}\n",
        pf.dynamic_code_reach
    ));
    out.push_str(&format!(
        "# stats modules={} templates={} fact_units={} nodes={} constraints={} tokens={} functions={} gen_ms={:.1} solve_ms={:.1} derive_ms={:.1} pops={} work={} aborted={}\n",
        s.modules, s.templates, s.fact_units, s.nodes, s.constraints, s.tokens, s.functions, s.gen_ms, s.solve_ms, s.derive_ms, s.pops, s.work, s.aborted
    ));
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        for (id, b) in &bindings.locals {
            if let Some(o) = &b.indexed_owner {
                out.push_str(&format!("# indexed_owner module={mi} local={id} kind={} min_len={} exact_len={:?} fixed_len={:?} named={} allocations={:?}\n", o.kind, o.min_len, o.exact_len, o.fixed_len, o.named, o.allocations));
            }
            // DESIGN-p4l1 §5.6: each binding the facts give `Arr`;
            // Value records: each one they give `Record`.
            if matches!(b.rep, crate::bindings::Rep::Arr(_)) {
                out.push_str(&format!(
                    "# arr_rep module={mi} local={id} rep={}\n",
                    b.rep.name()
                ));
            }
            if matches!(b.rep, crate::bindings::Rep::Record(_)) {
                out.push_str(&format!(
                    "# record_rep module={mi} local={id} rep={}\n",
                    b.rep.name()
                ));
            }
            // Fact IM (`const_arrays`): a rooted `const` of immutable Arrays,
            // and its constant contents.
            if b.immutable_array {
                out.push_str(&format!("# immutable_array module={mi} local={id}\n"));
            }
            if let Some(c) = &b.const_elems {
                let v: Vec<String> = c
                    .iter()
                    .map(|b| format!("{}", f64::from_bits(*b)))
                    .collect();
                out.push_str(&format!(
                    "# const_array module={mi} local={id} elems=[{}]\n",
                    v.join(",")
                ));
            }
        }
    }
    // DESIGN-p4l1 §5.6: each field read call (b1), its key's interval at
    // the call, what the read reads from, and the in-floor verdict.
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        for (offset, c) in &bindings.field_read_calls {
            let key = bindings
                .call_arg_ranges
                .binary_search_by_key(offset, |(o, _)| *o)
                .ok()
                .and_then(|at| bindings.call_arg_ranges[at].1.get(c.index_arg as usize))
                .copied()
                .flatten()
                .map_or("top".to_string(), |(lo, hi)| format!("[{lo},{hi}]"));
            let rep = c
                .array
                .map_or("boxed".to_string(), |r| crate::bindings::Rep::Arr(r).name());
            out.push_str(&format!(
                "# field_read_call module={mi} call={offset} field={} key={key} rep={rep} in_floor={}\n",
                c.field, c.in_floor as u8
            ));
        }
    }
    // Each call whose result the facts prove a Number (a canonical double
    // for its consumers), by the call's source offset.
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        for offset in &bindings.number_calls {
            out.push_str(&format!("# number_call module={mi} call={offset}\n"));
        }
    }
    // N1: what decides each Number local's representation.
    for l in &pf.rep_probe {
        out.push_str(l);
        out.push('\n');
    }
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        for (func, s) in &bindings.signatures {
            let params: Vec<String> = s
                .params
                .iter()
                .zip(&s.ranges)
                .map(|(r, iv)| match iv {
                    Some((lo, hi)) => format!("{}[{lo},{hi}]", r.name()),
                    None => r.name(),
                })
                .collect();
            out.push_str(&format!(
                "# signature module={mi} func={func} params=({}) ret={}\n",
                params.join(","),
                s.ret.name()
            ));
        }
        for func in &bindings.record_demoted {
            out.push_str(&format!(
                "# record-signature module={mi} func={func} DEMOTED a source call is not a typed call of its module\n"
            ));
        }
        // Value records VR-4b: what codegen lowers as a record array.
        for (id, r) in &bindings.record_array_locals {
            out.push_str(&format!("# record_array module={mi} local={id} of={r}\n"));
        }
        for (at, k, r) in &bindings.record_array_reads {
            out.push_str(&format!(
                "# record_array module={mi} read={at}.{k} of={r}\n"
            ));
        }
        for (id, r) in &bindings.record_array_birth_locals {
            out.push_str(&format!(
                "# record_array module={mi} birth-local={id} of={r}\n"
            ));
        }
        for (at, r) in &bindings.record_array_birth_stores {
            out.push_str(&format!(
                "# record_array module={mi} birth-store={at} of={r}\n"
            ));
        }
        for (c, k, r) in &bindings.record_array_birth_fields {
            out.push_str(&format!(
                "# record_array module={mi} birth-field={c}.{k} of={r}\n"
            ));
        }
    }
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        let proven = bindings.collection_walks.iter().map(|at| (at, 1));
        let open = bindings.collection_walks_open.iter().map(|at| (at, 0));
        for (at, index) in proven.chain(open) {
            out.push_str(&format!(
                "# collection_walk module={mi} at={at} index={index}\n"
            ));
        }
    }
    // Rule R-SWITCH-TOTAL: each body whose `undefined` result the values
    // of its `switch` discriminant decide.
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        for (func, open) in &bindings.switch_totals {
            out.push_str(&format!(
                "# switch_total module={mi} func={func} open={}\n",
                *open as u8
            ));
        }
    }
    // N6: each module binding the facts give one Number.
    for (mi, bindings) in pf.bindings.iter().enumerate() {
        for (id, value) in &bindings.const_numbers {
            out.push_str(&format!(
                "# const_number module={mi} local={id} value={value}\n"
            ));
        }
    }
    out.push_str(&format!(
        "# indexed_metadata_pristine {}\n",
        pf.indexed_metadata_pristine()
    ));
    // The value-record ledger (empty with the switch off).
    for l in crate::records::ledger_lines(&pf.templates, &pf.record_arrays) {
        out.push_str(&l);
        out.push('\n');
    }
    out.push_str(&format!(
        "# interp {}\n",
        pf.interp.clone().unwrap_or_else(|| "none".into())
    ));
    if let Some(a) = &pf.activation {
        out.push_str(&format!("# activation {a}\n"));
    }
    if let Some(n) = pf.escaped_inactive {
        out.push_str(&format!("# escaped-inactive={n}\n"));
    }
    if let Some(n) = pf.activation_missed {
        out.push_str(&format!("# activation-missed={n}\n"));
    }
    if pf.activation_rounds > 1 {
        out.push_str(&format!("# activation-rounds={}\n", pf.activation_rounds));
    }
    out.push_str(&format!("# top_calls {}\n", s.top_calls));
    out.push_str(&format!(
        "# field_truthy rules {} removing {}\n",
        s.field_truthy.0, s.field_truthy.1
    ));
    for r in &s.solve_counters {
        out.push_str(r);
        out.push('\n');
    }
    for r in &s.field_truthy_rows {
        out.push_str(r);
        out.push('\n');
    }
    for l in pf.family_reach.iter().flat_map(|f| f.dump_lines()) {
        out.push_str(&l);
        out.push('\n');
    }
    if let Some(d) = &pf.native_dispatch {
        let n = pf.dispatch_obligations().count();
        out.push_str(&format!("{} obligations={n}\n", d.dump_line()));
        for o in &pf.member_ops {
            out.push_str(&o.dump_line());
            out.push('\n');
        }
    }
    for (k, n, ms) in &s.profile {
        out.push_str(&format!("# profile {k} {n} {ms:.1}\n"));
    }
    out.push_str(&format!("# pts_entries {}\n", s.pts_entries));
    for (l, n, mix) in &s.big_nodes {
        out.push_str(&format!("# bignode {l} {n} {mix}\n"));
    }
    out.push_str(&format!("# r1fields {}\n", s.builtin_fields.0));
    let k = s.builtin_fields.2;
    out.push_str(&format!(
        "# r1sinks ns={} ns_with_fields={} fn={} fn_with_fields={}\n",
        k[0], k[1], k[2], k[3]
    ));
    for (l, n) in &s.builtin_fields.1 {
        out.push_str(&format!("# r1field {l} {n}\n"));
    }
    out.push_str(&format!(
        "# sabotage {}\n",
        pf.sabotage.clone().unwrap_or_else(|| "none".into())
    ));
    for (i, p) in pf.module_paths.iter().enumerate() {
        out.push_str(&format!("M {i} {p}\n"));
    }
    let mut ts: Vec<&TemplateFacts> = pf.templates.iter().collect();
    ts.sort_by(|a, b| a.display.cmp(&b.display).then(a.id.cmp(&b.id)));
    for t in &ts {
        for l in template_lines(t) {
            out.push_str(&l);
            out.push('\n');
        }
    }
    for t in &ts {
        for l in fact_lines(t) {
            out.push_str(&l);
            out.push('\n');
        }
    }
    // MATHB1: the intrinsic-callee verdicts (`I <module>@<start> .<key> …`).
    for st in &pf.sites {
        match &st.intrinsic_callee {
            Some(crate::derive::IntrinsicCallee::Exact(n)) => out.push_str(&format!(
                "I {}@{} .{} exact {n}\n",
                st.module, st.byte_offset, st.key
            )),
            Some(crate::derive::IntrinsicCallee::No(why)) => out.push_str(&format!(
                "I {}@{} .{} no {why}\n",
                st.module, st.byte_offset, st.key
            )),
            None => {}
        }
    }
    for st in &pf.sites {
        let v = match &st.verdict {
            Verdict::OwnLength => "native:own-length".to_string(),
            Verdict::NativeMember => "native:member".to_string(),
            Verdict::HostMember { nullable } => {
                format!("host:member{}", if *nullable { "?" } else { "" })
            }
            Verdict::HostGet { nullable } => {
                format!("host:get{}", if *nullable { "?" } else { "" })
            }
            Verdict::HostSet { nullable } => {
                format!("host:set{}", if *nullable { "?" } else { "" })
            }
            Verdict::T0Mono => "T0".to_string(),
            Verdict::T0Set => "T0set".to_string(),
            Verdict::E0 => "E0".to_string(),
            Verdict::Dead => "dead".to_string(),
            Verdict::OwnDataOrAbsent => "own-data-or-absent".to_string(),
            Verdict::Throws => "throws".to_string(),
            Verdict::PerKind => "per-kind".to_string(),
            Verdict::NsExport => "ns-export".to_string(),
            Verdict::AccessorGet => format!("accessor-get:{}", st.targets.join(",")),
            Verdict::AccessorSet => format!("accessor-set:{}", st.targets.join(",")),
            Verdict::AddsKey => "adds-key".to_string(),
            Verdict::KnownObjectStore => "known-object-store".to_string(),
            Verdict::ProxyTrap => "proxy-trap".to_string(),
            Verdict::IntrinsicCall => "intrinsic-call".to_string(),
            Verdict::No(r) => format!("no:{r}"),
        };
        out.push_str(&format!(
            "S {} {} .{} call={} fixed={} recv={{{}}} top={} targets={{{}}} verdict={}\n",
            st.module,
            st.byte_offset,
            crate::model::esc_key(&st.key),
            b(st.is_call),
            b(st.fixed_shape),
            st.receivers.join(","),
            b(st.top),
            st.targets.join(","),
            v
        ));
    }
    let mut verdicts: std::collections::BTreeMap<&str, Vec<&crate::SiteFacts>> = Default::default();
    for site in &pf.sites {
        if let Some(unit) = &site.diagnostic_unit {
            verdicts.entry(unit).or_default().push(site);
        }
    }
    for (unit, lines) in &pf.diagnostics {
        for site in verdicts.get(unit.as_str()).into_iter().flatten() {
            let bodies: Vec<String> = site
                .bodies
                .iter()
                .map(|(id, name)| format!("[{id},{}]", crate::diagnostics::quote(name)))
                .collect();
            out.push_str(&format!(
                "D {{\"record\":\"verdict\",\"unit\":{},\"file\":{},\"start\":{},\"key\":{},\"call\":{},\"verdict\":{},\"cause\":{},\"bodies\":[{}]}}\n",
                crate::diagnostics::quote(unit), crate::diagnostics::quote(&pf.module_paths[site.module as usize]),
                site.byte_offset, crate::diagnostics::quote(&site.key), site.is_call,
                crate::diagnostics::quote(&format!("{:?}", site.verdict)),
                match crate::ledger::verdict_cause(&site.verdict) {
                    None => "null".to_string(),
                    Some(Ok(c)) => crate::diagnostics::quote(c.name()),
                    Some(Err(_)) => crate::diagnostics::quote("unclassified"),
                },
                bodies.join(",")));
            for (copy, v) in &site.diagnostic_copies {
                out.push_str(&format!(
                    "D {{\"record\":\"copy-verdict\",\"unit\":{},\"file\":{},\"start\":{},\"key\":{},\"call\":{},\"copy\":{},\"verdict\":{}}}\n",
                    crate::diagnostics::quote(unit), crate::diagnostics::quote(&pf.module_paths[site.module as usize]),
                    site.byte_offset, crate::diagnostics::quote(&site.key), site.is_call,
                    crate::diagnostics::quote(copy), crate::diagnostics::quote(&format!("{v:?}"))));
            }
        }
        // DECISIONS 225: the bodies the whole program can run, the
        // exemption of the per-unit <= whole residual (`dead_site`).
        for (file, id, name) in &pf.body_reach.bodies {
            out.push_str(&format!(
                "D {{\"record\":\"active\",\"unit\":{},\"file\":{},\"fn\":{id},\"name\":{}}}\n",
                crate::diagnostics::quote(unit),
                crate::diagnostics::quote(file),
                crate::diagnostics::quote(name)
            ));
        }
        for line in lines {
            out.push_str("D {");
            out.push_str(&format!("\"unit\":{},", crate::diagnostics::quote(unit)));
            out.push_str(&line[1..]);
            out.push('\n');
        }
    }
    out
}

/// Dump only: appends the diagnostic records that were streamed to the sidecar
/// (`FactsConfig::diag_sidecar`) in unit order, then removes the sidecar.
pub fn append_streamed(pf: &ProgramFacts, out: &mut impl std::io::Write) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let Some((path, spans)) = &pf.diag_stream else {
        return Ok(());
    };
    let mut f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    for &(at, n) in spans {
        if n == 0 {
            continue;
        }
        buf.resize(n as usize, 0);
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut buf)?;
        out.write_all(&buf)?;
    }
    drop(f);
    std::fs::remove_file(path)
}

pub fn relations_text(pf: &ProgramFacts) -> Option<String> {
    let rel = pf.relations.as_ref()?;
    let mut out = String::with_capacity(rel.len() * 24);
    out.push_str("# wpfacts relations v1\n");
    for (i, n) in pf.tok_names.iter().enumerate() {
        out.push_str(&format!("tokname {i} {n}\n"));
    }
    for l in rel {
        out.push_str(l);
        out.push('\n');
    }
    Some(out)
}

pub fn module_digests(pf: &ProgramFacts) -> Vec<u64> {
    let n = pf.module_paths.len();
    // The templates each module can observe: its own, and those in its
    // sites' receiver sets (deduplicated before any text is built).
    let mut seen: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); n];
    let by_display: std::collections::HashMap<&str, usize> = pf
        .templates
        .iter()
        .enumerate()
        .map(|(i, t)| (t.display.as_str(), i))
        .collect();
    for (i, t) in pf.templates.iter().enumerate() {
        if let Some(m) = t.module {
            if (m as usize) < n {
                seen[m as usize].insert(i);
            }
        }
    }
    for s in &pf.sites {
        let m = s.module as usize;
        if m >= n {
            continue;
        }
        for r in &s.receivers {
            if let Some(&i) = by_display.get(r.as_str()) {
                seen[m].insert(i);
            }
        }
    }
    // One hash per template, combined in id order per module.
    let per_tmpl: Vec<u64> = pf
        .templates
        .iter()
        .map(|t| {
            let mut h = FNV_OFFSET;
            for l in template_lines(t) {
                fnv(&mut h, &l);
            }
            h
        })
        .collect();
    let global = pf.interp.clone().unwrap_or_default();
    let sab = pf.sabotage.clone().unwrap_or_default();
    seen.into_iter()
        .map(|ids| {
            let mut h = FNV_OFFSET;
            fnv(&mut h, "wpfacts-v1");
            fnv(&mut h, &global);
            fnv(&mut h, &format!("{:?}", pf.dynamic_code_reach));
            fnv(&mut h, &sab);
            fnv(&mut h, &format!("{:?}", pf.typed_metadata_written));
            fnv(&mut h, &format!("{:?}", pf.array_methods_written));
            for i in ids {
                fnv(&mut h, &format!("{:016x}", per_tmpl[i]));
            }
            h
        })
        .collect()
}

/// `.perry_facts` payload: the claims about the class templates a module
/// defines. Little-endian; parsed by perry-runtime `contracts::facts`.
///
/// ```text
/// "PFCT" u32 version=2 u32 count
///   u32 class_id  u32 flags(bit0 prefix_stable, bit1 fixed_layout)
///   u16 nanc  u32 ancestor_class_id * nanc
///   u16 name_len name  u16 nkeys
///     u16 key_len key  u8 flags(bit0 readonly, bit1 definite, bit2 birth)
///     u16 kind_mask (0xffff = no claim; prim bits; bit7 object)
/// ```
pub fn contract_section(pf: &ProgramFacts, module: u32) -> Vec<u8> {
    let mut recs: Vec<Vec<u8>> = Vec::new();
    // A class id names one runtime class: its claims are what every
    // description of it says (per unit, several units describe one layout),
    // and a layout the census broke claims nothing (its readers hold TOP).
    let stable = pf.stable_classes();
    for t in &pf.templates {
        if t.module != Some(module) {
            continue;
        }
        let Some(cid) = t.class_id else {
            continue;
        };
        if cid == 0 {
            continue;
        }
        let prefix_stable = stable.contains_key(&cid);
        let claims_any = prefix_stable
            || t.fields
                .iter()
                .any(|f| f.readonly || f.kind.mask() != 0xffff);
        if !claims_any {
            continue;
        }
        let mut r = Vec::new();
        r.extend_from_slice(&cid.to_le_bytes());
        let flags = (prefix_stable as u32) | (((prefix_stable && t.fixed_layout) as u32) << 1);
        r.extend_from_slice(&flags.to_le_bytes());
        r.extend_from_slice(&(t.ancestors.len() as u16).to_le_bytes());
        for a in &t.ancestors {
            r.extend_from_slice(&a.to_le_bytes());
        }
        let name = t.display.as_bytes();
        r.extend_from_slice(&(name.len().min(u16::MAX as usize) as u16).to_le_bytes());
        r.extend_from_slice(&name[..name.len().min(u16::MAX as usize)]);
        let keys: Vec<_> = t.fields.iter().take(u16::MAX as usize).collect();
        r.extend_from_slice(&(keys.len() as u16).to_le_bytes());
        for f in keys {
            let k = f.key.as_bytes();
            r.extend_from_slice(&(k.len().min(u16::MAX as usize) as u16).to_le_bytes());
            r.extend_from_slice(&k[..k.len().min(u16::MAX as usize)]);
            let birth = t.birth_keys.iter().any(|b| *b == f.key);
            let fl = (f.readonly as u8) | ((f.definite as u8) << 1) | ((birth as u8) << 2);
            r.push(fl);
            r.extend_from_slice(&f.kind.mask().to_le_bytes());
        }
        recs.push(r);
    }
    if recs.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"PFCT");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(recs.len() as u32).to_le_bytes());
    for r in recs {
        out.extend_from_slice(&r);
    }
    // Keep each module's blob 8-byte aligned so blobs concatenated by the
    // linker stay parseable back to back.
    while out.len() % 8 != 0 {
        out.push(0);
    }
    out
}

fn matches_name(display: &str, name: &str) -> bool {
    display == name
        || display
            .rsplit_once(':')
            .is_some_and(|(_, tail)| tail == name)
}

/// Plant one wrong fact (negative control, design 6.5).
pub fn apply_sabotage(ts: &mut [TemplateFacts], spec: &str) {
    let Some((what, target)) = spec.split_once(':') else {
        return;
    };
    let (target, value) = match target.split_once('=') {
        Some((t, v)) => (t, Some(v)),
        None => (target, None),
    };
    let (tname, key) = match target.rsplit_once('.') {
        Some((t, k)) if what != "prefix_stable" && what != "fixed_layout" => (t, Some(k)),
        _ => (target, None),
    };
    for t in ts.iter_mut().filter(|t| matches_name(&t.display, tname)) {
        match (what, key) {
            ("prefix_stable", _) => t.prefix_stable = true,
            ("fixed_layout", _) => {
                t.prefix_stable = true;
                t.fixed_layout = true;
            }
            ("readonly", Some(k)) => {
                for f in t.fields.iter_mut().filter(|f| f.key == k) {
                    f.readonly = true;
                }
            }
            ("definite", Some(k)) => {
                for f in t.fields.iter_mut().filter(|f| f.key == k) {
                    f.definite = true;
                }
            }
            ("kind", Some(k)) => {
                let p = match value.unwrap_or("num") {
                    "str" => crate::model::prim::STR,
                    "bool" => crate::model::prim::BOOL,
                    "obj" => 0,
                    _ => crate::model::prim::NUM,
                };
                for f in t.fields.iter_mut().filter(|f| f.key == k) {
                    f.kind.top = false;
                    f.kind.prims = p;
                    f.kind.funcs = 0;
                    f.kind.builtin_objs = 0;
                    if p != 0 {
                        f.kind.objs.clear();
                    } else if f.kind.objs.is_empty() {
                        f.kind.objs.push("sabotage".into());
                    }
                }
            }
            _ => continue,
        }
        t.sabotaged = true;
    }
}

/// Complete bounded-test solver output, including primitive and activation state.
#[cfg(test)]
pub(crate) fn solver_state(m: &crate::model::Model) -> String {
    use std::fmt::Write;
    let mut out = format!("solve work={} aborted={}\n", m.work_total(), m.aborted);
    for (i, n) in m.nodes.iter().enumerate() {
        writeln!(
            out,
            "node {i} prim={} dropped={} pts={:?}",
            n.prim,
            n.dropped(),
            n.pts.to_sorted()
        )
        .unwrap();
    }
    if let Some(a) = &m.act {
        let mut on: Vec<_> = a.on.iter().collect();
        on.sort();
        let mut walked: Vec<_> = a.walked.iter().collect();
        walked.sort();
        writeln!(
            out,
            "activation fixed={} on={on:?} walked={walked:?}",
            a.fixed
        )
        .unwrap();
    }
    out
}
