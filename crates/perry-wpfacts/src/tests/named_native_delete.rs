use super::*;

fn keys_proven(delete: &str) -> bool {
    let pf = facts(&format!(
        r#"
        function clean(o: any, k: string) {{ {delete} }}
        clean({{metadata: 1}}, "metadata");
        clean(Object, process.argv[2]);
        const C: any = Object;
        console.log(C.keys({{x:1}}).length);
    "#
    ));
    let s = pf.sites.iter().find(|s| s.key == "keys").unwrap();
    matches!(s.verdict, Verdict::NativeMember)
}

#[test]
fn deleting_metadata_preserves_object_keys() {
    assert!(keys_proven("delete o.metadata;"));
}

#[test]
fn deleting_the_member_or_an_unknown_key_still_invalidates_it() {
    assert!(!keys_proven("delete o.keys;"));
    assert!(!keys_proven("delete o[k];"));
}
