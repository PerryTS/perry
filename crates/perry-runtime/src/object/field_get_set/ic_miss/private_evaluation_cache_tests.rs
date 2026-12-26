use super::*;

const CID: u32 = 62_443;
const FIELD: &[u8] = b"#v";
const METHOD: &[u8] = b"#m";

/// One evaluation of the class: its class object and an instance that carries
/// `#v` and the brand of the private methods.
unsafe fn evaluation(value: f64) -> (f64, f64) {
    let class = crate::object::js_object_alloc(CID, 0);
    crate::object::class_registry::js_object_mark_class(class as i64);
    let class = crate::value::js_nanbox_pointer(class as i64);
    note_private_template_evaluated(CID);
    let instance = crate::object::js_object_alloc(CID, 0);
    crate::object::shapes::stamp_evaluation_holder(instance, class.to_bits());
    let instance = crate::value::js_nanbox_pointer(instance as i64);
    let key = crate::string::js_string_from_bytes(FIELD.as_ptr(), FIELD.len() as u32);
    js_private_field_add(
        instance,
        CID,
        crate::value::js_nanbox_string(key as i64),
        value,
    );
    js_private_brand_add(instance, CID);
    (class, instance)
}

fn read(object: f64, this: f64) -> f64 {
    let key = format!("#<perry:private-value:{CID}:#v>");
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    js_private_field_site_get(
        object,
        this,
        CID,
        FIELD.as_ptr(),
        FIELD.len() as u32,
        std::ptr::null_mut(),
        crate::value::js_nanbox_string(key as i64),
    )
}

fn has(object: f64, this: f64) -> bool {
    let answer =
        js_private_brand_check(object, this, CID, FIELD.as_ptr(), FIELD.len() as u32, 0, 0);
    answer.to_bits() == crate::value::TAG_TRUE
}

unsafe fn proven(object: f64, this: f64, name: &[u8], is_field: bool) -> bool {
    evaluated_private_hit(object, this, CID, name, is_field).is_some()
}

/// The second access of an evaluation needs no name resolution, whichever
/// evaluation ran in between, and proves nothing for another evaluation.
#[test]
fn an_access_is_proven_for_its_own_evaluation_only() {
    unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let (_, a) = evaluation(1.0);
        let (_, b) = evaluation(2.0);
        assert!(!proven(a, a, FIELD, true));
        assert_eq!((read(a, a), read(b, b)), (1.0, 2.0));
        assert!(proven(a, a, FIELD, true) && proven(b, b, FIELD, true));
        assert!(!proven(b, a, FIELD, true) && !proven(a, b, FIELD, true));
        // A proof of the field is no proof of the brand, nor of another name.
        assert!(!proven(a, a, FIELD, false) && !proven(a, a, b"#w", true));
        assert!(has(a, a) && !has(b, a) && !has(a, b));
        assert_eq!((read(a, a), read(b, b)), (1.0, 2.0));
    }
}

/// The running member's evaluation decides, not its receiver.
#[test]
fn the_lexical_evaluation_is_part_of_the_proof() {
    unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let (class_a, a) = evaluation(1.0);
        let (class_b, b) = evaluation(2.0);
        private_lexical_brand_push(class_a);
        assert_eq!(read(a, b), 1.0);
        assert!(proven(a, b, FIELD, true));
        private_lexical_brand_pop();
        assert!(!proven(a, b, FIELD, true));
        private_lexical_brand_push(class_b);
        assert!(!proven(a, b, FIELD, true) && !has(a, b));
        assert_eq!(read(b, a), 2.0);
        private_lexical_brand_pop();
    }
}

#[test]
fn a_proven_write_stores_and_a_method_proof_covers_the_brand() {
    unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let (_, a) = evaluation(1.0);
        let (_, b) = evaluation(2.0);
        read(a, a);
        assert!(evaluated_private_field_set(a, a, CID, FIELD, 5.0));
        assert!(!evaluated_private_field_set(b, a, CID, FIELD, 6.0));
        assert_eq!((read(a, a), read(b, b)), (5.0, 2.0));
        evaluated_private_learn(a, a, CID, METHOD, false);
        assert!(proven(a, a, METHOD, false) && !proven(b, a, METHOD, false));
    }
}
