//! The reference an expression works on is evaluated before its operands: the
//! object and key of an assignment target, the receiver and callee of a call.
//! When an operand suspends, those parts move to temps ahead of it.

use perry_hir::lower::receiver_local_call;
use perry_hir::stable_hash::same_expr_structure;
use perry_hir::types::{LocalId, Type};
use perry_hir::{
    ArrayElement, CallArg, CompareOp, Expr, ImportSpecifier, LogicalOp, Module, ModuleKind, Stmt,
    UnaryOp,
};
use perry_hir::{Export, WithSetFallback};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// `object` is the guarded receiver of a private getter, whose read runs code.
fn is_private_accessor(object: &Expr) -> bool {
    matches!(object, Expr::PrivateGuard { kind: 2..=4, .. })
}

/// `guarded == null || !(#name in guarded)`, for a guarded receiver.
fn lacks_private_name(guarded: &Expr) -> Option<Expr> {
    let Expr::PrivateGuard {
        class_name,
        class_id,
        field_name,
        kind,
        op,
        receiver_is_brand_owner,
        object,
    } = guarded
    else {
        return None;
    };
    Some(Expr::Logical {
        byte_offset: 0,
        op: LogicalOp::Or,
        left: Box::new(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::LooseEq,
            left: object.clone(),
            right: Box::new(Expr::Null),
        }),
        right: Box::new(Expr::Unary {
            op: UnaryOp::Not,
            operand: Box::new(Expr::PrivateBrandCheck {
                class_name: class_name.clone(),
                class_id: *class_id,
                field_name: field_name.clone(),
                kind: *kind,
                is_static: *op >= 2,
                receiver_is_brand_owner: *receiver_is_brand_owner,
                object: object.clone(),
            }),
        }),
    })
}

/// What an import names, and what its module assigns again after declaring it.
#[derive(Clone, Debug, PartialEq)]
pub enum ImportedName {
    Binding {
        assigned: bool,
    },
    /// The assigned exports of the module; `None` when they are not known. The
    /// exports of a namespace it exports follow its name and a dot:
    /// `export * as star` gives `star.f`, or `star.*` when they are not known.
    Namespace {
        assigned: Option<HashSet<String>>,
    },
}

/// The namespace object of an import, or one below it.
struct Namespace<'a> {
    /// The assigned exports of the imported module; `None` when not known.
    assigned: Option<&'a HashSet<String>>,
    /// Where the exports of this one are in `assigned`: ``, `star.`.
    path: String,
}

impl Namespace<'_> {
    fn assigns(&self, export: &str) -> bool {
        self.assigned.is_none_or(|names| {
            names.contains(&format!("{}{export}", self.path))
                || !self.path.is_empty() && names.contains(&format!("{}*", self.path))
        })
    }

    fn assigns_any(&self) -> bool {
        self.assigned
            .is_none_or(|names| names.iter().any(|name| name.starts_with(&self.path)))
    }
}

/// What the module says about names a later read could see changed.
#[derive(Default)]
struct ModuleNames {
    /// Locals written after their declaration.
    reassigned: HashSet<LocalId>,
    /// Locals that a function other than their own can assign.
    shared: HashSet<LocalId>,
    /// Locals whose only value is an object, from their declaration on.
    objects: HashSet<LocalId>,
    /// Properties defined with a getter, so reading one can run code.
    accessors: HashSet<String>,
    /// Properties the module assigns: a call reads the function first.
    written: HashSet<String>,
    /// Whether it assigns a property by a computed key.
    writes_computed: bool,
    /// Names imported from a compiled module.
    imported: HashMap<String, ImportedName>,
    /// Locals that hold a namespace: the import, and the path below it.
    namespace_locals: HashMap<LocalId, (String, String)>,
}

impl ModuleNames {
    /// The namespace `expr` names, if it is one.
    fn namespace(&self, expr: &Expr) -> Option<Namespace<'_>> {
        let (name, path) = match expr {
            Expr::ExternFuncRef { name, .. } => (name, ""),
            Expr::LocalGet(id) => {
                let (name, path) = self.namespace_locals.get(id)?;
                (name, path.as_str())
            }
            Expr::PropertyGet {
                object, property, ..
            } => {
                let outer = self.namespace(object)?;
                let inner = Namespace {
                    assigned: Some(outer.assigned?),
                    path: format!("{}{property}.", outer.path),
                };
                return inner.assigns_any().then_some(inner);
            }
            _ => return None,
        };
        match self.imported.get(name)? {
            ImportedName::Namespace { assigned } => Some(Namespace {
                assigned: assigned.as_ref(),
                path: path.to_string(),
            }),
            ImportedName::Binding { .. } => None,
        }
    }

    /// Note that the local `id` holds `value`, if that is a namespace.
    fn bind(&mut self, id: LocalId, value: &Expr) {
        let Some(Namespace { path, .. }) = self.namespace(value) else {
            return;
        };
        let import = match root(value) {
            Expr::ExternFuncRef { name, .. } => name.clone(),
            Expr::LocalGet(id) => self.namespace_locals[id].0.clone(),
            _ => return,
        };
        self.namespace_locals.insert(id, (import, path));
    }

    /// Note the aliases of namespaces that `stmt` declares. A declaration
    /// comes before its uses, so an alias of an alias finds the first one.
    /// A module that awaits declares its constants first (`split`) and gives
    /// them their one value later.
    fn bind_aliases(&mut self, stmt: &Stmt, split: &mut HashSet<LocalId>) {
        match stmt {
            Stmt::Let {
                id,
                init: Some(init),
                lexical,
                ..
            } if !self.reassigned.contains(id) => {
                // A `var` is undefined ahead of its declaration.
                if *lexical && makes_object(init) {
                    self.objects.insert(*id);
                }
                self.bind(*id, init)
            }
            Stmt::Let {
                id,
                mutable: false,
                init: None,
                ..
            } => {
                split.insert(*id);
            }
            Stmt::Expr(Expr::LocalSet(id, value)) if split.contains(id) => self.bind(*id, value),
            _ => {}
        }
        perry_hir::walker::stmt_for_each_child(stmt, &mut |child| self.bind_aliases(child, split));
    }

    /// Whether `expr` reads an import binding, by its name or as a member of a
    /// namespace, that its module can assign meanwhile.
    fn assigned_import(&self, expr: &Expr) -> bool {
        match expr {
            Expr::ExternFuncRef { name, .. } => matches!(
                self.imported.get(name),
                Some(ImportedName::Binding { assigned: true })
            ),
            Expr::PropertyGet {
                object, property, ..
            } => self
                .namespace(object)
                .is_some_and(|namespace| namespace.assigns(property)),
            Expr::IndexGet { object, .. } => self
                .namespace(object)
                .is_some_and(|namespace| namespace.assigns_any()),
            _ => false,
        }
    }
}

fn makes_object(init: &Expr) -> bool {
    matches!(
        init,
        Expr::Array(..)
            | Expr::ArraySpread(_)
            | Expr::Object(_)
            | Expr::New { .. }
            | Expr::MapNew
            | Expr::MapNewFromArray(_)
            | Expr::SetNew
            | Expr::SetNewFromArray(_)
            | Expr::DateNew(_)
    )
}

/// Whether `expr` is the null check of a receiver (`lower_call` states one ahead
/// of a typed operation) that is an object: it does nothing.
pub(crate) fn is_check_of_object(expr: &Expr) -> bool {
    let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = expr
    else {
        return false;
    };
    matches!(
        (condition.as_ref(), then_expr.as_ref(), else_expr.as_ref()),
        (
            Expr::Compare { op: CompareOp::LooseEq, left, right, .. },
            Expr::PropertyGet { .. },
            Expr::Undefined,
        ) if matches!(right.as_ref(), Expr::Null) && is_object(left)
    )
}

/// Whether `expr` reads a local that always holds an object.
fn is_object(expr: &Expr) -> bool {
    matches!(expr, Expr::LocalGet(id) if NAMES.with(|names| names.borrow().objects.contains(id)))
}

/// `a` in `a.b.c`.
fn root(mut expr: &Expr) -> &Expr {
    while let Expr::PropertyGet { object, .. } = expr {
        expr = object;
    }
    expr
}

fn assigned_import(expr: &Expr) -> bool {
    NAMES.with(|names| names.borrow().assigned_import(expr))
}

thread_local! {
    static NAMES: RefCell<ModuleNames> = RefCell::new(ModuleNames::default());
    static IMPORTED: RefCell<HashMap<String, ImportedName>> = RefCell::new(HashMap::new());
}

/// Set what the imports of the next module name, by local name. The driver
/// knows it: the exporting modules are other modules. An import left out counts
/// as assigned.
pub fn set_imported_names(names: HashMap<String, ImportedName>) {
    IMPORTED.with(|imported| *imported.borrow_mut() = names);
}

/// The exported names of `module` whose own binding it assigns after declaring
/// it.
pub fn assigned_exports(module: &Module) -> HashSet<String> {
    let mut exported: HashMap<LocalId, Vec<&str>> = HashMap::new();
    let mut assigned = HashSet::new();
    for_each_var(&module.init, false, &mut |id, name, nested| {
        // `var x = 1; var x = 2`, or a `var` that a loop or a branch runs.
        if nested || exported.contains_key(&id) {
            let names = exported_as(module, name);
            assigned.extend(names.map(|name| name.to_string()));
        }
        exported
            .entry(id)
            .or_insert_with(|| exported_as(module, name).collect());
    });
    exported.retain(|_, names| !names.is_empty());
    if !exported.is_empty() {
        perry_hir::walker::module_for_each_expr(module, &mut |expr| {
            let names = written_local(expr).and_then(|id| exported.get(&id));
            assigned.extend(names.into_iter().flatten().map(|name| name.to_string()));
        });
    }
    assigned
}

/// The names `module` exports its own binding `name` under.
fn exported_as<'a>(module: &'a Module, name: &'a str) -> impl Iterator<Item = &'a str> {
    module
        .exports
        .iter()
        .filter_map(move |export| match export {
            Export::Named { local, exported } if local == name => Some(exported.as_str()),
            _ => None,
        })
}

/// Each declaration in `stmts` that can be a binding of the module: all at the
/// top level, and the `var`s of nested statements.
fn for_each_var<'a>(
    stmts: impl IntoIterator<Item = &'a Stmt>,
    nested: bool,
    f: &mut dyn FnMut(LocalId, &'a str, bool),
) {
    for stmt in stmts {
        if let Stmt::Let {
            id, name, lexical, ..
        } = stmt
            && (!nested || !lexical)
        {
            f(*id, name, nested);
        }
        perry_hir::walker::stmt_for_each_child(stmt, &mut |child| for_each_var([child], true, f));
    }
}

/// Every local that `stmts` declares, outside their closures.
fn declared<'a>(stmts: impl IntoIterator<Item = &'a Stmt>, ids: &mut HashSet<LocalId>) {
    for stmt in stmts {
        if let Stmt::Let { id, .. } = stmt {
            ids.insert(*id);
        }
        perry_hir::walker::stmt_for_each_child(stmt, &mut |child| declared([child], ids));
    }
}

/// The local `expr` writes.
fn written_local(expr: &Expr) -> Option<LocalId> {
    match expr {
        Expr::LocalSet(id, _)
        | Expr::Update { id, .. }
        | Expr::WithSet {
            fallback: WithSetFallback::Local(id),
            ..
        } => Some(*id),
        _ => None,
    }
}

/// `value`, bound to the temp `id`, may be a namespace: `ns.f?.(x)` calls
/// through the temp.
pub(super) fn bind_temp(id: LocalId, value: &Expr) {
    NAMES.with(|names| names.borrow_mut().bind(id, value));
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
            let (local, unknown) = match specifier {
                ImportSpecifier::Named { local, .. } | ImportSpecifier::Default { local } => {
                    (local, ImportedName::Binding { assigned: true })
                }
                ImportSpecifier::Namespace { local } => {
                    (local, ImportedName::Namespace { assigned: None })
                }
            };
            let known = IMPORTED.with(|imported| imported.borrow().get(local).cloned());
            names
                .imported
                .insert(local.clone(), known.unwrap_or(unknown));
        }
    }
    declared(&module.init, &mut names.shared);
    perry_hir::walker::module_for_each_expr(module, &mut |expr| match expr {
        Expr::Closure {
            mutable_captures, ..
        } => names.shared.extend(mutable_captures),
        write if written_local(write).is_some() => {
            names.reassigned.extend(written_local(write));
        }
        Expr::PropertySet { property, .. } => {
            names.written.insert(property.clone());
        }
        Expr::PutValueSet { key, .. } | Expr::IndexSet { index: key, .. } => match string_of(key) {
            Some(key) => {
                names.written.insert(key);
            }
            None => names.writes_computed = true,
        },
        Expr::ObjectDefineProperty(_, key, descriptor) if may_have_getter(module, descriptor) => {
            names.accessors.extend(string_of(key));
        }
        Expr::Call { callee, args, .. } => {
            if let (Expr::ExternFuncRef { name, .. }, [_, key, getter, _]) =
                (callee.as_ref(), args.as_slice())
                && name == "js_object_define_accessor"
                && !matches!(getter, Expr::Undefined)
            {
                names.accessors.extend(string_of(key));
            }
        }
        _ => {}
    });
    let mut split = HashSet::new();
    let mut aliases = |body: &[Stmt]| {
        body.iter()
            .for_each(|stmt| names.bind_aliases(stmt, &mut split));
    };
    aliases(&module.init);
    module.functions.iter().for_each(|f| aliases(&f.body));
    for class in &module.classes {
        let accessors = class.getters.iter().chain(&class.setters).map(|(_, f)| f);
        let methods = class.methods.iter().chain(&class.static_methods);
        let computed = class.computed_members.iter().map(|member| &member.function);
        let functions = class.constructor.iter().chain(methods);
        functions
            .chain(accessors)
            .chain(computed)
            .for_each(|f| aliases(&f.body));
    }
    perry_hir::walker::module_for_each_expr(module, &mut |expr| {
        if let Expr::Closure { body, .. } = expr {
            aliases(body);
        }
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
    fn hoist_to_temp(&mut self, expr: &mut Expr) {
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
            _ => self.hoist_to_temp(expr),
        }
    }

    /// The same for a key, which is a plain value.
    fn key(&mut self, expr: &mut Expr) {
        match expr {
            Expr::LocalGet(_) => self.part(expr),
            _ if super::is_fixed(expr) => {}
            _ => self.hoist_to_temp(expr),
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
    /// a getter, is written somewhere in the module or is an `assigned` export
    /// of a namespace, and call the value it gave with `object` as `this`:
    /// nothing is read off the function, which may be a Proxy or have a `call`
    /// of its own.
    /// A value that is no function is called as it is, for the TypeError.
    /// A member of a global or a module (`console.log`) stays a call by name:
    /// codegen knows it by its spelling, and it may have no value to read.
    /// Answers whether it did.
    fn call_member(&mut self, call: &mut Expr, assigned: bool) -> bool {
        let (Expr::Call { callee, .. } | Expr::CallSpread { callee, .. }) = &*call else {
            return false;
        };
        let may_change = NAMES.with(|names| {
            let names = names.borrow();
            match callee.as_ref() {
                Expr::PropertyGet { object, .. } if is_private_accessor(object) => true,
                Expr::PropertyGet { property, .. } => {
                    names.accessors.contains(property) || names.written.contains(property)
                }
                Expr::IndexGet { .. } => {
                    names.writes_computed
                        || !names.accessors.is_empty()
                        || !names.written.is_empty()
                }
                _ => false,
            }
        });
        let object = match callee.as_ref() {
            Expr::PropertyGet { object, .. } | Expr::IndexGet { object, .. }
                if assigned
                    || may_change
                        && (is_private_accessor(object)
                            || !matches!(object.as_ref(), Expr::PrivateGuard { kind, .. } if *kind != 0))
                        && (super::is_fixed(object) || !is_static_path(object)) =>
            {
                object.as_ref().clone()
            }
            _ => return false,
        };
        let mut method = callee.as_ref().clone();
        self.hoist_to_temp(&mut method);
        let values = match call {
            Expr::Call { callee, args, .. } => {
                **callee = method.clone();
                for arg in args.iter_mut() {
                    if !matches!(arg, Expr::Undefined | Expr::Null | Expr::Bool(_))
                        && !matches!(arg, Expr::Number(_) | Expr::Integer(_) | Expr::String(_))
                    {
                        self.hoist_to_temp(arg);
                    }
                }
                Expr::Array(args.clone(), None)
            }
            Expr::CallSpread { callee, args, .. } => {
                **callee = method.clone();
                let elements = std::mem::take(args).into_iter().map(|arg| match arg {
                    CallArg::Expr(value) => ArrayElement::Expr(value),
                    CallArg::Spread(value) => ArrayElement::Spread(value),
                });
                let mut values = Expr::ArraySpread(elements.collect());
                self.hoist_to_temp(&mut values);
                args.push(CallArg::Spread(values.clone()));
                values
            }
            _ => unreachable!("matched above"),
        };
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
        true
    }

    /// The read of `object.name` in a call that keeps it after the arguments
    /// throws for a null `object` before them. `member`'s parts have moved, so
    /// naming it twice evaluates nothing twice.
    fn require_object(&mut self, member: Expr) {
        let (Expr::PropertyGet { object, .. } | Expr::IndexGet { object, .. }) = &member else {
            return;
        };
        // So does the read of a private name that `object` does not have.
        if let Some(condition) = lacks_private_name(object) {
            self.hoisted.push(Stmt::If {
                condition,
                then_branch: vec![Stmt::Expr(member)],
                else_branch: None,
            });
            return;
        }
        // An access path stays by name; only a receiver that is a value of its
        // own can be null.
        let checked = match object.as_ref() {
            Expr::LocalGet(_) => !is_object(object),
            Expr::StaticFieldGet { .. } => true,
            Expr::ExternFuncRef { name, .. } => NAMES.with(|names| {
                matches!(
                    names.borrow().imported.get(name),
                    Some(ImportedName::Binding { .. })
                )
            }),
            _ => false,
        };
        if !checked {
            return;
        }
        self.hoisted.push(Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::LooseEq,
                left: object.clone(),
                right: Box::new(Expr::Null),
            },
            then_branch: vec![Stmt::Expr(member)],
            else_branch: None,
        });
    }

    /// `new Name(...)` and `Name.method(...)` name an imported class by its
    /// spelling. When its module assigns the binding, call the value instead.
    fn class_by_value(&mut self, expr: &mut Expr) {
        let (class, args) = match expr {
            Expr::New {
                class_name,
                args,
                cap_args_appended: 0,
                ..
            }
            | Expr::StaticMethodCall {
                class_name, args, ..
            } => (class_name, args),
            _ => return,
        };
        let mut callee = Expr::ExternFuncRef {
            name: class.clone(),
            param_types: Vec::new(),
            return_type: Type::Any,
        };
        if !args.iter().any(self.suspends) || !assigned_import(&callee) {
            return;
        }
        self.hoist_to_temp(&mut callee);
        *expr = match std::mem::replace(expr, Expr::Undefined) {
            Expr::New {
                class_name,
                args,
                byte_offset,
                byte_end,
                ..
            } => Expr::NewDynamic {
                callee: Box::new(callee),
                args,
                byte_offset,
                byte_end,
                callee_text: Some(class_name.into()),
                cjs_class_ref: None,
            },
            Expr::StaticMethodCall {
                method_name,
                args,
                byte_offset,
                callee_text,
                ..
            } => Expr::Call {
                callee: Box::new(Expr::PropertyGet {
                    object: Box::new(callee),
                    property: method_name,
                    byte_offset,
                    byte_end: 0,
                }),
                args,
                type_args: Vec::new(),
                byte_offset,
                byte_end: 0,
                callee_text,
            },
            _ => unreachable!("matched above"),
        };
    }

    /// An array or set mutation names its receiver by a local. When an operand
    /// or another function assigns that one, the mutation becomes a call, whose
    /// receiver is read first.
    fn mutated_local(&mut self, expr: &mut Expr) {
        fn add_writes(expr: &Expr, writes: &mut HashSet<LocalId>) {
            writes.extend(written_local(expr));
            perry_hir::walker::walk_expr_children(expr, &mut |child| add_writes(child, writes));
        }
        let mut writes = HashSet::new();
        add_writes(expr, &mut writes);
        let call = NAMES.with(|names| {
            let names = names.borrow();
            writes.extend(names.reassigned.intersection(&names.shared));
            receiver_local_call(expr, &writes)
        });
        if let Some(call) = call {
            *expr = call;
        }
    }

    /// Move the parts of `expr`'s reference ahead of the operand that suspends.
    pub(super) fn settle(&mut self, expr: &mut Expr) {
        self.class_by_value(expr);
        if (self.suspends)(expr) {
            self.mutated_local(expr);
        }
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
                    self.hoist_to_temp(target);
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
                let assigned = assigned_import(callee);
                self.callee(callee);
                let member = callee.as_ref().clone();
                if !self.call_member(expr, assigned) {
                    self.require_object(member);
                }
            }
            Expr::NewDynamicSpread { callee, args, .. } if self.any_suspends(args) => {
                self.part(callee);
            }
            Expr::CallSpread { callee, args, .. } if self.any_suspends(args) => {
                let assigned = assigned_import(callee);
                self.callee(callee);
                let member = callee.as_ref().clone();
                if !self.call_member(expr, assigned) {
                    self.require_object(member);
                }
            }
            _ => {}
        }
    }

    fn any_suspends(&self, args: &[CallArg]) -> bool {
        args.iter().any(|arg| {
            let (CallArg::Expr(arg) | CallArg::Spread(arg)) = arg;
            (self.suspends)(arg)
        })
    }

    fn callee(&mut self, callee: &mut Expr) {
        match callee {
            Expr::PropertyGet { object, .. } => self.part(object),
            Expr::IndexGet { object, index, .. } => {
                self.part(object);
                self.key(index);
            }
            Expr::LocalGet(_) | Expr::ExternFuncRef { .. } => self.part(callee),
            // `(0, o.f)(..)` calls the value of `o.f`, without a receiver.
            Expr::Sequence(values) => match values.last() {
                Some(Expr::PropertyGet { .. } | Expr::ExternFuncRef { .. })
                    if values.last().is_some_and(assigned_import) =>
                {
                    self.hoist_to_temp(callee)
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// `console`, `Object`, `process.stdout`, `ns.inner`: a leaf that is no local
/// and no receiver, or a property path from one. Of an import, only a binding
/// that its module never assigns, not the members of its value.
fn is_static_path(expr: &Expr) -> bool {
    match expr {
        Expr::PropertyGet { object, .. } if NAMES.with(|n| imports(&n.borrow(), object)) => {
            NAMES.with(|n| n.borrow().namespace(object).is_some()) && !assigned_import(expr)
        }
        Expr::PropertyGet { object, .. } => is_static_path(object),
        Expr::LocalGet(_)
        | Expr::This
        | Expr::ArrayPop(_)
        | Expr::ArrayShift(_)
        | Expr::New { .. }
        | Expr::StaticMethodCall { .. }
        | Expr::SuperMethodCall { .. }
        | Expr::NativeMethodCall { .. } => false,
        Expr::ExternFuncRef { .. } => !assigned_import(expr),
        _ => {
            let mut leaf = true;
            perry_hir::walker::walk_expr_children(expr, &mut |_| leaf = false);
            leaf
        }
    }
}

/// Whether `expr` is an import or a member path from one.
fn imports(names: &ModuleNames, expr: &Expr) -> bool {
    match expr {
        Expr::PropertyGet { object, .. } => imports(names, object),
        Expr::ExternFuncRef { name, .. } => names.imported.contains_key(name),
        _ => false,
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
            Stmt::Let { init, .. } => Some(init.expect("a temp has a value")),
            // The null check of a receiver that stays in place.
            Stmt::If { .. } => None,
            other => panic!("{other:?}"),
        };
        hoisted.into_iter().filter_map(init).collect()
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

    /// A module that assigns its export `live`, exports the namespace of a
    /// module that does the same as `star`, and one nobody knows as `cycle`.
    fn namespace() -> ImportedName {
        ImportedName::Namespace {
            assigned: Some(HashSet::from(
                ["live", "star.live", "cycle.*"].map(str::to_string),
            )),
        }
    }

    fn with_names(reassigned: &[LocalId], accessors: &[&str]) {
        let names = ModuleNames {
            reassigned: reassigned.iter().copied().collect(),
            accessors: accessors.iter().map(|name| name.to_string()).collect(),
            imported: HashMap::from([
                ("live".to_string(), ImportedName::Binding { assigned: true }),
                (
                    "fixed".to_string(),
                    ImportedName::Binding { assigned: false },
                ),
                ("ns".to_string(), namespace()),
            ]),
            ..ModuleNames::default()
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
            (extern_ref("fixed"), false),
            (member(extern_ref("fixed"), "items"), true),
            (extern_ref("ns"), false),
            (member(extern_ref("ns"), "live"), true),
            (member(extern_ref("ns"), "box"), false),
            (member(member(extern_ref("ns"), "box"), "items"), true),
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
    fn a_receiver_that_stays_is_checked_before_a_suspending_argument() {
        with_names(&[], &[]);
        let checks = |arg| {
            let mut expr = call(member(Expr::LocalGet(8), "run"), vec![arg]);
            let (mut next_id, mut hoisted) = (100, Vec::new());
            Hoist {
                next_id: &mut next_id,
                hoisted: &mut hoisted,
                suspends: is_await,
                full: no_hoist,
            }
            .settle(&mut expr);
            hoisted
        };
        assert!(matches!(
            checks(awaited()).as_slice(),
            [Stmt::If { then_branch, .. }]
                if matches!(then_branch.as_slice(), [Stmt::Expr(Expr::PropertyGet { .. })])
        ));
        assert!(checks(Expr::Integer(1)).is_empty());
    }

    #[test]
    fn a_mutation_of_an_assigned_local_works_on_the_value_read_first() {
        fn holds_await(expr: &Expr) -> bool {
            let mut found = is_await(expr);
            perry_hir::walker::walk_expr_children(expr, &mut |child| found |= holds_await(child));
            found
        }
        let settled = |value| {
            let mut expr = Expr::ArrayPush {
                array_id: 8,
                value: Box::new(value),
                field_writeback: None,
            };
            let (mut next_id, mut hoisted) = (100, Vec::new());
            Hoist {
                next_id: &mut next_id,
                hoisted: &mut hoisted,
                suspends: holds_await,
                full: no_hoist,
            }
            .settle(&mut expr);
            (expr, hoisted)
        };
        with_names(&[8], &[]);
        let (own, _) = settled(awaited());
        assert!(matches!(own, Expr::ArrayPush { .. }), "no one assigns 8");
        NAMES.with(|names| names.borrow_mut().shared.insert(8));
        let (call, hoisted) = settled(awaited());
        assert!(matches!(call, Expr::Call { .. }));
        assert!(matches!(
            hoisted.as_slice(),
            [
                Stmt::Let {
                    init: Some(Expr::LocalGet(8)),
                    ..
                },
                Stmt::If { .. }
            ]
        ));
        let (sync, _) = settled(Expr::Integer(1));
        assert!(matches!(sync, Expr::ArrayPush { .. }));
    }

    #[test]
    fn a_local_that_holds_an_object_needs_no_null_check() {
        with_names(&[], &[]);
        let declare = |id, lexical| Stmt::Let {
            lexical,
            byte_offset: 0,
            id,
            name: String::new(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::MapNew),
        };
        NAMES.with(|names| {
            let mut names = names.borrow_mut();
            names.bind_aliases(&declare(8, true), &mut HashSet::new());
            names.bind_aliases(&declare(9, false), &mut HashSet::new());
        });
        assert!(is_object(&Expr::LocalGet(8)));
        assert!(!is_object(&Expr::LocalGet(9)), "a var is undefined first");
    }

    /// Only an import that its module assigns loses its call by name.
    #[test]
    fn an_assigned_import_is_called_by_the_value_it_had() {
        with_names(&[], &[]);
        bind_temp(50, &extern_ref("ns"));
        let star = || member(extern_ref("ns"), "star");
        let last_of = |value| Expr::Sequence(vec![Expr::Integer(0), value]);
        for (callee, moves) in [
            (extern_ref("live"), true),
            (extern_ref("fixed"), false),
            (member(extern_ref("ns"), "live"), true),
            (member(extern_ref("ns"), "fixed"), false),
            (member(Expr::LocalGet(50), "live"), true),
            (member(star(), "live"), true),
            (member(star(), "fixed"), false),
            (member(member(extern_ref("ns"), "cycle"), "any"), true),
            (last_of(member(extern_ref("ns"), "live")), true),
            (last_of(member(extern_ref("ns"), "fixed")), false),
        ] {
            let text = format!("{callee:?}");
            let mut expr = call(callee, vec![awaited()]);
            assert_eq!(!settle(&mut expr).is_empty(), moves, "{text}");
        }
        for (class_name, moves) in [("live", true), ("fixed", false)] {
            let mut new = Expr::New {
                class_name: class_name.to_string(),
                args: vec![awaited()],
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
                byte_end: 0,
            };
            assert_eq!(settle(&mut new).len(), usize::from(moves));
            assert_eq!(matches!(new, Expr::NewDynamic { .. }), moves);
        }
    }

    #[test]
    fn an_export_is_assigned_when_its_binding_is_written_again() {
        let declare = |id, name: &str, lexical| Stmt::Let {
            lexical,
            byte_offset: 0,
            id,
            name: name.to_string(),
            ty: Type::Any,
            mutable: true,
            init: None,
        };
        let mut module = Module::new("t");
        for (id, name) in [(1, "a"), (2, "b"), (3, "twice"), (4, "branch")] {
            module.init.push(declare(id, name, false));
            module.exports.push(Export::Named {
                local: name.to_string(),
                exported: format!("{name}2"),
            });
        }
        let write = Expr::LocalSet(2, Box::new(Expr::Integer(1)));
        module.init.push(Stmt::Expr(write));
        module.init.push(declare(3, "twice", false));
        module.init.push(Stmt::If {
            condition: Expr::Bool(true),
            // The other `a` belongs to the block.
            then_branch: vec![declare(4, "branch", false), declare(5, "a", true)],
            else_branch: None,
        });
        let names = ["b2", "twice2", "branch2"].map(str::to_string);
        assert_eq!(assigned_exports(&module), HashSet::from(names));
    }

    /// `const star = ns.star`, declared at once or split from its value, and
    /// an alias of that alias.
    #[test]
    fn an_alias_of_a_namespace_names_it() {
        let declare = |id, init| Stmt::Let {
            lexical: true,
            byte_offset: 0,
            id,
            name: format!("l{id}"),
            ty: Type::Any,
            mutable: false,
            init,
        };
        let star = || member(extern_ref("ns"), "star");
        let mut names = ModuleNames {
            imported: HashMap::from([("ns".to_string(), namespace())]),
            reassigned: HashSet::from([2]),
            ..ModuleNames::default()
        };
        let mut split = HashSet::new();
        for stmt in [
            declare(1, Some(star())),
            declare(2, None),
            Stmt::Expr(Expr::LocalSet(2, Box::new(star()))),
            declare(4, Some(Expr::LocalGet(1))),
            declare(5, Some(extern_ref("ns"))),
        ] {
            names.bind_aliases(&stmt, &mut split);
        }
        NAMES.with(|n| *n.borrow_mut() = names);
        let direct = |id| member(Expr::LocalGet(id), "live");
        for (callee, moves) in [
            (direct(1), true),
            (direct(2), true),
            (direct(4), true),
            (direct(5), true),
            (member(Expr::LocalGet(1), "fixed"), false),
            (member(member(Expr::LocalGet(5), "star"), "live"), true),
        ] {
            let text = format!("{callee:?}");
            let mut expr = call(callee, vec![awaited()]);
            assert_eq!(!settle(&mut expr).is_empty(), moves, "{text}");
        }
    }

    #[test]
    fn a_member_the_module_writes_is_read_before_the_arguments() {
        let mut module = Module::new("t");
        module.init.push(Stmt::Expr(store(
            Expr::LocalGet(1),
            Expr::String("run".into()),
            Expr::Integer(1),
        )));
        scan_module(&module);
        for (name, moves) in [("run", true), ("walk", false)] {
            let mut expr = call(member(Expr::LocalGet(8), name), vec![awaited()]);
            assert_eq!(!settle(&mut expr).is_empty(), moves, "{name}");
        }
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
