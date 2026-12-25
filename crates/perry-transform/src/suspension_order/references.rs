//! The reference an expression works on is evaluated before its operands: the
//! object and key of an assignment target, the receiver and callee of a call.
//! When an operand suspends, those parts move to temps ahead of it.

use perry_hir::stable_hash::same_expr_structure;
use perry_hir::types::{LocalId, Type};
use perry_hir::{CompareOp, Expr, ImportSpecifier, Module, ModuleKind, Stmt, WithSetFallback};
use std::cell::RefCell;
use std::collections::HashSet;

/// What the module says about names a later read could see changed.
#[derive(Default)]
struct ModuleNames {
    /// Locals written after their declaration.
    reassigned: HashSet<LocalId>,
    /// Properties defined with a getter, so reading one can run code.
    accessors: HashSet<String>,
    /// Names imported from a compiled module, which may assign them again.
    imported: HashSet<String>,
}

thread_local! {
    static NAMES: RefCell<ModuleNames> = RefCell::new(ModuleNames::default());
}

/// Record `module`'s names for the pass that is about to hoist its suspensions.
pub(crate) fn scan_module(module: &Module) {
    let mut names = ModuleNames::default();
    for class in &module.classes {
        names
            .accessors
            .extend(class.getters.iter().map(|(name, _)| name.clone()));
    }
    for import in &module.imports {
        if import.is_native || import.module_kind != ModuleKind::NativeCompiled {
            continue;
        }
        for specifier in &import.specifiers {
            if let ImportSpecifier::Named { local, .. } = specifier {
                names.imported.insert(local.clone());
            }
        }
    }
    perry_hir::walker::module_for_each_expr(module, &mut |expr| match expr {
        Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
            names.reassigned.insert(*id);
        }
        Expr::WithSet {
            fallback: WithSetFallback::Local(id) | WithSetFallback::SloppyImplicit(id),
            ..
        } => {
            names.reassigned.insert(*id);
        }
        Expr::ObjectDefineProperty(_, key, descriptor) if may_have_getter(module, descriptor) => {
            names.accessors.extend(string_of(key));
        }
        Expr::Call { callee, args, .. } => {
            if let (Expr::ExternFuncRef { name, .. }, [_, key, getter, _]) =
                (callee.as_ref(), args.as_slice())
            {
                if name == "js_object_define_accessor" && !matches!(getter, Expr::Undefined) {
                    names.accessors.extend(string_of(key));
                }
            }
        }
        _ => {}
    });
    NAMES.with(|n| *n.borrow_mut() = names);
}

/// Whether a property descriptor can hold a `get`: a literal shows its keys.
fn may_have_getter(module: &Module, descriptor: &Expr) -> bool {
    match descriptor {
        Expr::Object(entries) => entries.iter().any(|(key, _)| key == "get"),
        Expr::New { class_name, .. } => module
            .classes
            .iter()
            .find(|class| class.name == *class_name && class.is_literal_shape())
            .is_none_or(|shape| shape.fields.iter().any(|field| field.name == "get")),
        _ => true,
    }
}

fn string_of(expr: &Expr) -> Option<String> {
    match expr {
        Expr::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// The hoist of one pass, and where its statements go.
pub(super) struct Hoist<'a> {
    pub(super) next_id: &'a mut LocalId,
    pub(super) hoisted: &'a mut Vec<Stmt>,
    pub(super) suspends: fn(&Expr) -> bool,
    pub(super) full: fn(&mut Expr, &mut LocalId, &mut Vec<Stmt>),
}

impl Hoist<'_> {
    fn to_temp(&mut self, expr: &mut Expr) {
        let first_temp = *self.next_id;
        (self.full)(expr, self.next_id, self.hoisted);
        // A temp of the hoist itself is already written once, in order.
        if matches!(expr, Expr::LocalGet(id) if *id >= first_temp) {
            return;
        }
        let id = *self.next_id;
        *self.next_id += 1;
        self.hoisted.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id,
            name: format!("__reference_{id}"),
            ty: Type::Any,
            mutable: false,
            init: Some(std::mem::replace(expr, Expr::LocalGet(id))),
        });
    }

    /// Evaluate one part of a reference here, unless evaluating it later is
    /// the same: a local that is never reassigned, a constant, or a path of
    /// names from a global or a module, whose spelling codegen reads.
    fn part(&mut self, expr: &mut Expr) {
        match expr {
            // The brand check belongs to the access; only its object is a part.
            Expr::PrivateGuard { object, .. } => self.part(object),
            Expr::LocalGet(id) if !NAMES.with(|n| n.borrow().reassigned.contains(id)) => {}
            _ if super::is_fixed(expr) || is_static_path(expr) => {}
            _ => self.to_temp(expr),
        }
    }

    /// The same for a key, which is a plain value.
    fn key(&mut self, expr: &mut Expr) {
        match expr {
            Expr::LocalGet(_) => self.part(expr),
            _ if super::is_fixed(expr) => {}
            _ => self.to_temp(expr),
        }
    }

    /// The parts of an assignment target `object[key] = value`.
    fn target(&mut self, object: &mut Expr, key: Option<&mut Expr>, value: &Expr) {
        let value = (self.suspends)(value);
        if value || key.as_ref().is_some_and(|key| (self.suspends)(key)) {
            self.part(object);
        }
        if let Some(key) = key.filter(|_| value) {
            self.key(key);
        }
    }

    /// `object.name(...args)` read `object.name` before `args` when `name` has
    /// a getter, and call the value it gave with `object` as `this`: nothing is
    /// read off the function, which may be a Proxy or have a `call` of its own.
    /// A value that is no function is called as it is, for the TypeError.
    /// A member of a global or a module (`console.log`) stays a call by name:
    /// codegen knows it by its spelling, and it may have no value to read.
    fn call_getter(&mut self, call: &mut Expr) {
        let Expr::Call { callee, args, .. } = call else {
            return;
        };
        let has_getter = NAMES.with(|names| match callee.as_ref() {
            Expr::PropertyGet { property, .. } => names.borrow().accessors.contains(property),
            Expr::IndexGet { .. } => !names.borrow().accessors.is_empty(),
            _ => false,
        });
        let object = match callee.as_ref() {
            Expr::PropertyGet { object, .. } | Expr::IndexGet { object, .. }
                if has_getter
                    && !matches!(object.as_ref(), Expr::PrivateGuard { .. })
                    && (super::is_fixed(object) || !is_static_path(object)) =>
            {
                object.as_ref().clone()
            }
            _ => return,
        };
        let mut method = callee.as_ref().clone();
        self.to_temp(&mut method);
        for arg in args.iter_mut() {
            if !matches!(arg, Expr::Undefined | Expr::Null | Expr::Bool(_))
                && !matches!(arg, Expr::Number(_) | Expr::Integer(_) | Expr::String(_))
            {
                self.to_temp(arg);
            }
        }
        let values = Expr::Array(args.clone(), None);
        **callee = method.clone();
        let refused = std::mem::replace(call, Expr::Undefined);
        *call = Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(Expr::TypeOf(Box::new(method.clone()))),
                right: Box::new(Expr::String("function".to_string())),
            }),
            then_expr: Box::new(Expr::ReflectApply {
                func: Box::new(method),
                this_arg: Box::new(object),
                args: Box::new(values),
            }),
            else_expr: Box::new(refused),
        };
    }

    /// Move the parts of `expr`'s reference ahead of the operand that suspends.
    pub(super) fn settle(&mut self, expr: &mut Expr) {
        match expr {
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => {
                // The receiver repeats the target; it is not evaluated again.
                let same = same_expr_structure(target, receiver);
                if (self.suspends)(target) {
                    self.to_temp(target);
                }
                self.target(target, Some(key), value);
                if same {
                    **receiver = target.as_ref().clone();
                }
            }
            Expr::PropertySet { object, value, .. } => self.target(object, None, value),
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } => self.target(object, Some(index), value),
            Expr::IndexGet { object, index, .. } if (self.suspends)(index) => self.part(object),
            Expr::In { property, object } if (self.suspends)(object) => self.key(property),
            Expr::NewDynamic { callee, args, .. } if args.iter().any(self.suspends) => {
                self.part(callee);
            }
            Expr::Call { callee, args, .. } if args.iter().any(self.suspends) => {
                self.callee(callee);
                self.call_getter(expr);
            }
            Expr::CallSpread { callee, args, .. }
                if args.iter().any(|arg| {
                    let (perry_hir::CallArg::Expr(arg) | perry_hir::CallArg::Spread(arg)) = arg;
                    (self.suspends)(arg)
                }) =>
            {
                self.callee(callee);
            }
            _ => {}
        }
    }

    fn callee(&mut self, callee: &mut Expr) {
        match callee {
            Expr::PropertyGet { object, .. } => self.part(object),
            Expr::IndexGet { object, index, .. } => {
                self.part(object);
                self.key(index);
            }
            Expr::LocalGet(_) => self.part(callee),
            _ => {}
        }
    }
}

/// `console`, `Object`, `process.stdout`, `ns.inner`: a leaf that is no local
/// and no receiver, or a property path from one.
fn is_static_path(expr: &Expr) -> bool {
    match expr {
        Expr::PropertyGet { object, .. } => is_static_path(object),
        Expr::LocalGet(_)
        | Expr::This
        | Expr::ArrayPop(_)
        | Expr::ArrayShift(_)
        | Expr::New { .. }
        | Expr::StaticMethodCall { .. }
        | Expr::SuperMethodCall { .. }
        | Expr::NativeMethodCall { .. } => false,
        Expr::ExternFuncRef { name, .. } => !NAMES.with(|n| n.borrow().imported.contains(name)),
        _ => {
            let mut leaf = true;
            perry_hir::walker::walk_expr_children(expr, &mut |_| leaf = false);
            leaf
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_await(expr: &Expr) -> bool {
        matches!(expr, Expr::Await(..))
    }

    /// Hoists nothing itself, so an await stays where it is.
    fn no_hoist(_: &mut Expr, _: &mut LocalId, _: &mut Vec<Stmt>) {}

    fn settle(expr: &mut Expr) -> Vec<Expr> {
        let (mut next_id, mut hoisted) = (100, Vec::new());
        Hoist {
            next_id: &mut next_id,
            hoisted: &mut hoisted,
            suspends: is_await,
            full: no_hoist,
        }
        .settle(expr);
        let init = |stmt| match stmt {
            Stmt::Let { init, .. } => init.expect("a temp has a value"),
            other => panic!("{other:?}"),
        };
        hoisted.into_iter().map(init).collect()
    }

    fn awaited() -> Expr {
        Expr::Await(Box::new(Expr::Integer(1)), 0)
    }

    fn call(callee: Expr, args: Vec<Expr>) -> Expr {
        Expr::Call {
            callee: Box::new(callee),
            args,
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        }
    }

    fn member(object: Expr, property: &str) -> Expr {
        Expr::PropertyGet {
            object: Box::new(object),
            property: property.to_string(),
            byte_offset: 0,
            byte_end: 0,
        }
    }

    fn extern_ref(name: &str) -> Expr {
        Expr::ExternFuncRef {
            name: name.to_string(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }
    }

    fn store(target: Expr, key: Expr, value: Expr) -> Expr {
        Expr::PutValueSet {
            receiver: Box::new(target.clone()),
            target: Box::new(target),
            key: Box::new(key),
            value: Box::new(value),
            strict: true,
            byte_offset: 0,
            byte_end: 0,
            element_offset: 0,
        }
    }

    fn with_names(reassigned: &[LocalId], accessors: &[&str]) {
        let names = ModuleNames {
            reassigned: reassigned.iter().copied().collect(),
            accessors: accessors.iter().map(|name| name.to_string()).collect(),
            imported: HashSet::from(["live".to_string()]),
        };
        NAMES.with(|n| *n.borrow_mut() = names);
    }

    #[test]
    fn a_store_evaluates_its_target_once_and_its_key_first() {
        with_names(&[], &[]);
        let make = || call(Expr::FuncRef(1), Vec::new());
        let mut expr = store(make(), call(Expr::FuncRef(2), Vec::new()), awaited());
        let temps = settle(&mut expr);
        assert!(
            matches!(
                temps.as_slice(),
                [Expr::Call { callee: object, .. }, Expr::Call { callee: key, .. }]
                    if matches!(**object, Expr::FuncRef(1)) && matches!(**key, Expr::FuncRef(2))
            ),
            "{temps:?}"
        );
        let Expr::PutValueSet {
            target, receiver, ..
        } = &expr
        else {
            unreachable!()
        };
        assert!(matches!(**target, Expr::LocalGet(100)));
        assert!(matches!(**receiver, Expr::LocalGet(100)));

        // `a[i++] = await f(i)`: an update has no operand expression.
        let update = Expr::Update {
            id: 7,
            op: perry_hir::UpdateOp::Increment,
            prefix: false,
        };
        let mut expr = store(Expr::LocalGet(8), update, awaited());
        assert!(matches!(
            settle(&mut expr).as_slice(),
            [Expr::Update { .. }]
        ));

        // An awaited target is awaited once, with nothing after it to wait for.
        let mut expr = store(awaited(), Expr::String("p".into()), Expr::Integer(1));
        assert_eq!(settle(&mut expr).len(), 1);
    }

    #[test]
    fn a_receiver_moves_only_when_a_later_read_can_differ() {
        with_names(&[7], &[]);
        for (object, moves) in [
            (Expr::LocalGet(7), true),
            (Expr::LocalGet(8), false),
            (Expr::This, false),
            (member(Expr::This, "items"), true),
            (member(Expr::GlobalThisExpr, "console"), false),
            (extern_ref("live"), true),
            (extern_ref("js_helper"), false),
            (call(Expr::FuncRef(1), Vec::new()), true),
        ] {
            let text = format!("{object:?}");
            let mut expr = call(member(object, "run"), vec![awaited()]);
            assert_eq!(settle(&mut expr).len(), usize::from(moves), "{text}");
        }
        let mut sync = call(member(Expr::LocalGet(7), "run"), vec![Expr::Integer(1)]);
        assert!(settle(&mut sync).is_empty());
    }

    #[test]
    fn a_data_descriptor_defines_no_getter() {
        let entry = |key: &str| (key.to_string(), Expr::Integer(1));
        let module = Module::new("t");
        let has = |keys: &[&str]| {
            may_have_getter(
                &module,
                &Expr::Object(keys.iter().map(|k| entry(k)).collect()),
            )
        };
        assert!(has(&["configurable", "get"]));
        assert!(!has(&["value", "writable"]));
        assert!(may_have_getter(&module, &Expr::LocalGet(1)));
    }

    #[test]
    fn a_write_inside_with_reassigns_the_local_it_falls_back_to() {
        let mut module = Module::new("t");
        module.init.push(Stmt::Expr(Expr::WithSet {
            object: Box::new(Expr::LocalGet(9)),
            property: "o".to_string(),
            value: Box::new(Expr::Integer(1)),
            fallback: WithSetFallback::Local(7),
            strict: false,
        }));
        scan_module(&module);
        let mut expr = call(member(Expr::LocalGet(7), "run"), vec![awaited()]);
        assert_eq!(settle(&mut expr).len(), 1);
    }

    #[test]
    fn a_getter_is_read_before_the_arguments() {
        with_names(&[], &["run"]);
        let mut expr = call(member(Expr::LocalGet(8), "run"), vec![awaited()]);
        let temps = settle(&mut expr);
        assert!(
            matches!(
                temps.as_slice(),
                [Expr::PropertyGet { .. }, Expr::Await(..)]
            ),
            "{temps:?}"
        );
        let Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } = &expr
        else {
            panic!("{expr:?}");
        };
        // The saved value is called with the receiver, and nothing is read
        // again: neither `call` off the function nor the method off `m`.
        assert!(
            matches!(then_expr.as_ref(), Expr::ReflectApply { this_arg, .. }
                if matches!(this_arg.as_ref(), Expr::LocalGet(8))),
            "{then_expr:?}"
        );
        assert!(!format!("{then_expr:?}{else_expr:?}").contains("PropertyGet"));

        let mut other = call(member(Expr::LocalGet(8), "walk"), vec![awaited()]);
        assert!(settle(&mut other).is_empty());

        // `console.run(await x)`: a member of a global keeps its name.
        let mut global = call(member(Expr::GlobalGet(0), "run"), vec![awaited()]);
        assert!(settle(&mut global).is_empty());
        assert!(matches!(global, Expr::Call { .. }), "{global:?}");
    }
}
