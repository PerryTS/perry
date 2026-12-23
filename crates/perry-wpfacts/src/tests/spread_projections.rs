use super::copy_solver_model;

#[test]
fn spread_reads_and_suffixes_keep_distinct_inputs_separate() {
    let mut m = copy_solver_model();
    let src = m.node_l("spread");
    let other = m.node_l("other");
    let a = m.node_l("region");
    let b = m.node_l("region");
    let all = m.binding_spread(src, a);
    assert_eq!(all, m.binding_spread(src, a));
    assert_ne!(all, m.binding_spread(other, a));
    assert_ne!(all, m.binding_spread(src, b));
    let sp = crate::model::SpreadPosArgs {
        fixed: 0,
        tm: 0,
        src,
        joined: other,
    };
    m.spread_pos_bind(src, sp, &[]);
    let count = m.nodes.len();
    m.spread_pos_bind(src, sp, &[]);
    assert_eq!(count, m.nodes.len());
    m.spread_pos_bind(src, crate::model::SpreadPosArgs { tm: 1, ..sp }, &[]);
    assert!(m.nodes.len() > count);

    let r = m.node_l("rest");
    let q = m.node_l("rest");
    let tail = m.binding_rest_input(0, 1, None, r);
    assert_eq!(tail, m.binding_rest_input(0, 1, None, q));
    assert_ne!(tail, m.binding_rest_input(0, 0, None, q));
    assert_ne!(tail, m.binding_rest_input(1, 1, None, q));
    let arg = m.binding_rest_input(0, 0, Some(1), r);
    assert_eq!(arg, m.binding_rest_input(0, 1, Some(1), q));
    assert_ne!(arg, tail);
    assert_ne!(arg, m.binding_rest_input(0, 0, Some(0), q));
    assert_ne!(arg, m.binding_rest_input(1, 0, Some(1), r));
}
