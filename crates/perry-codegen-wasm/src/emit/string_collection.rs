//! String-literal collection extracted from emit/mod.rs (#1102 mechanical split).
//!
//! Pure move of `WasmModuleEmitter::{collect_strings, collect_strings_in_stmts,
//! collect_strings_in_stmt, collect_strings_in_expr}` onto a dedicated
//! inherent `impl WasmModuleEmitter` block.

use super::*;

impl WasmModuleEmitter {
    pub(super) fn collect_strings(&mut self, module: &perry_hir::ir::Module) {
        // Keep empty string at ID 0 (also seeded in StringPool::new). Bridge
        // names and compiler-generated strings are interned on demand during
        // code emission rather than pre-interned here.
        self.intern_string("");
        // The separator of a `join()` without an argument.
        self.intern_string(",");

        for func in &module.functions {
            for param in &func.params {
                if let Some(default) = &param.default {
                    self.collect_strings_in_expr(default);
                }
            }
            self.collect_strings_in_stmts(&func.body);
        }
        for stmt in &module.init {
            self.collect_strings_in_stmt(stmt);
        }
        for global in &module.globals {
            if let Some(init) = &global.init {
                self.collect_strings_in_expr(init);
            }
        }
        // Collect enum names and member names/values
        for enum_def in &module.enums {
            self.intern_string(&enum_def.name);
            for member in &enum_def.members {
                self.intern_string(&member.name);
                match &member.value {
                    EnumValue::String(s) => {
                        self.intern_string(s);
                        self.enum_values.insert(
                            (enum_def.name.clone(), member.name.clone()),
                            EnumResolvedValue::String(s.clone()),
                        );
                    }
                    EnumValue::Computed => {}
                    EnumValue::Number(n) => {
                        self.enum_values.insert(
                            (enum_def.name.clone(), member.name.clone()),
                            EnumResolvedValue::Number(if *n == 0.0 { 0.0 } else { *n }),
                        );
                    }
                }
            }
        }
        // Collect class names and method/field names
        for class in &module.classes {
            self.intern_string(&class.name);
            if let Some(display_name) = module.class_display_names.get(&class.id) {
                self.intern_string(display_name);
            }
            if let Some(parent) = &class.extends_name {
                self.intern_string(parent);
            }
            if let Some(ctor) = &class.constructor {
                self.collect_strings_in_stmts(&ctor.body);
                for param in &ctor.params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
            }
            for method in &class.methods {
                self.intern_string(&method.name);
                for param in &method.params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
                self.collect_strings_in_stmts(&method.body);
            }
            for method in &class.static_methods {
                self.intern_string(&method.name);
                for param in &method.params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
                self.collect_strings_in_stmts(&method.body);
            }
            for (name, getter) in &class.getters {
                self.intern_string(name);
                for param in &getter.params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
                self.collect_strings_in_stmts(&getter.body);
            }
            for (name, setter) in &class.setters {
                self.intern_string(name);
                for param in &setter.params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
                self.collect_strings_in_stmts(&setter.body);
            }
            for member in &class.computed_members {
                for param in &member.function.params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
                self.collect_strings_in_stmts(&member.function.body);
            }
            for field in &class.fields {
                self.intern_string(&field.name);
                if field.is_private && field.name.starts_with('#') {
                    self.intern_string(&super::expr::private_instance_key(
                        &field.name,
                        &class.name,
                    ));
                }
                if let Some(init) = &field.init {
                    self.collect_strings_in_expr(init);
                }
            }
            for field in &class.static_fields {
                self.intern_string(&field.name);
                if let Some(init) = &field.init {
                    self.collect_strings_in_expr(init);
                }
            }
        }
    }

    pub(super) fn collect_strings_in_stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.collect_strings_in_stmt(stmt);
        }
    }

    pub(super) fn collect_strings_in_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { id, name, init, .. } => {
                // A `PreallocateTdzBoxes` before this `Let` left a placeholder.
                if let Some(slot) = self.tdz_names.get_mut(&(self.current_mod_idx, *id)) {
                    if slot.is_empty() {
                        *slot = name.clone();
                        self.intern_string(name);
                    }
                }
                if let Some(e) = init {
                    self.collect_strings_in_expr(e);
                }
            }
            Stmt::Expr(e) => self.collect_strings_in_expr(e),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.collect_strings_in_expr(e);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_strings_in_expr(condition);
                self.collect_strings_in_stmts(then_branch);
                if let Some(eb) = else_branch {
                    self.collect_strings_in_stmts(eb);
                }
            }
            Stmt::While { condition, body } => {
                self.collect_strings_in_expr(condition);
                self.collect_strings_in_stmts(body);
            }
            Stmt::DoWhile { body, condition } => {
                self.collect_strings_in_stmts(body);
                self.collect_strings_in_expr(condition);
            }
            Stmt::Labeled { body, .. } => {
                self.collect_strings_in_stmt(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.collect_strings_in_stmt(i);
                }
                if let Some(c) = condition {
                    self.collect_strings_in_expr(c);
                }
                if let Some(u) = update {
                    self.collect_strings_in_expr(u);
                }
                self.collect_strings_in_stmts(body);
            }
            Stmt::Throw(e) => self.collect_strings_in_expr(e),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.collect_strings_in_stmts(body);
                if let Some(c) = catch {
                    self.collect_strings_in_stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.collect_strings_in_stmts(f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.collect_strings_in_expr(discriminant);
                for case in cases {
                    if let Some(t) = &case.test {
                        self.collect_strings_in_expr(t);
                    }
                    self.collect_strings_in_stmts(&case.body);
                }
            }
            Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
            Stmt::PreallocateTdzBoxes(ids) => {
                for id in ids {
                    self.tdz_names
                        .entry((self.current_mod_idx, *id))
                        .or_default();
                }
            }
            Stmt::PreallocateBoxes(_) | Stmt::ReleaseBoxes(_) => {}
        }
    }

    pub(super) fn collect_strings_in_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::ScopedTemp { value, body, .. } => {
                self.collect_strings_in_expr(value);
                self.collect_strings_in_expr(body);
            }
            Expr::String(s) => {
                self.intern_string(s);
            }
            Expr::WellKnownSymbol(name) => {
                self.intern_string(name);
            }
            Expr::Binary { left, right, .. }
            | Expr::Compare { left, right, .. }
            | Expr::Logical { left, right, .. } => {
                self.collect_strings_in_expr(left);
                self.collect_strings_in_expr(right);
            }
            Expr::Unary { operand, .. } => self.collect_strings_in_expr(operand),
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                self.collect_strings_in_expr(callee);
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::LocalSet(_, val) | Expr::GlobalSet(_, val) => {
                self.collect_strings_in_expr(val);
            }
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                self.collect_strings_in_expr(condition);
                self.collect_strings_in_expr(then_expr);
                self.collect_strings_in_expr(else_expr);
            }
            Expr::Closure { params, body, .. } => {
                for param in params {
                    if let Some(default) = &param.default {
                        self.collect_strings_in_expr(default);
                    }
                }
                self.collect_strings_in_stmts(body);
            }
            Expr::NativeMethodCall { args, object, .. } => {
                for a in args {
                    self.collect_strings_in_expr(a);
                }
                if let Some(obj) = object {
                    self.collect_strings_in_expr(obj);
                }
            }
            Expr::Array(elems, _) => {
                for e in elems {
                    self.collect_strings_in_expr(e);
                }
            }
            Expr::TaggedTemplateStrings { cooked, raw, .. } => {
                for e in cooked {
                    self.collect_strings_in_expr(e);
                }
                for s in raw {
                    self.intern_string(s);
                }
            }
            Expr::Object(fields) => {
                for (k, v) in fields {
                    self.intern_string(k);
                    self.collect_strings_in_expr(v);
                }
            }
            Expr::PropertyGet {
                object, property, ..
            } => {
                self.collect_strings_in_expr(object);
                self.intern_string(property);
            }
            Expr::PropertySet {
                object,
                value,
                property,
                ..
            } => {
                self.collect_strings_in_expr(object);
                self.collect_strings_in_expr(value);
                self.intern_string(property);
            }
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                self.collect_strings_in_expr(object);
                self.collect_strings_in_expr(index);
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } => {
                self.collect_strings_in_expr(object);
                self.collect_strings_in_expr(index);
                self.collect_strings_in_expr(value);
            }
            // `obj.prop = v` / `obj[i] = v` lower to PutValueSet; recurse into
            // all operands so string literals and TDZ bindings inside them are visited.
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => {
                self.collect_strings_in_expr(target);
                self.collect_strings_in_expr(key);
                self.collect_strings_in_expr(value);
                self.collect_strings_in_expr(receiver);
            }
            Expr::Await(e, _) | Expr::TypeOf(e) | Expr::Void(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::New {
                class_name, args, ..
            } => {
                // `class_new` is given the name of a class the program does not declare too.
                self.intern_string(class_name);
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::Update { .. } => {}
            Expr::Sequence(exprs) => {
                for e in exprs {
                    self.collect_strings_in_expr(e);
                }
            }
            Expr::EnumMember {
                enum_name,
                member_name,
            } => {
                self.intern_string(enum_name);
                self.intern_string(member_name);
            }
            Expr::StaticFieldGet {
                class_name,
                field_name,
            } => {
                self.intern_string(class_name);
                self.intern_string(field_name);
            }
            Expr::StaticFieldSet {
                class_name,
                field_name,
                value,
                ..
            } => {
                self.intern_string(class_name);
                self.intern_string(field_name);
                self.collect_strings_in_expr(value);
            }
            Expr::StaticMethodCall {
                class_name,
                method_name,
                args,
                ..
            } => {
                self.intern_string(class_name);
                self.intern_string(method_name);
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::InstanceOf { expr, ty, ty_expr } => {
                self.collect_strings_in_expr(expr);
                self.intern_string(ty);
                if let Some(ty_expr) = ty_expr {
                    self.collect_strings_in_expr(ty_expr);
                }
            }
            Expr::In { property, object } => {
                self.collect_strings_in_expr(property);
                self.collect_strings_in_expr(object);
            }
            Expr::Delete(e) => self.collect_strings_in_expr(e),
            Expr::RegExp { pattern, flags } => {
                self.intern_string(pattern);
                self.intern_string(flags);
            }
            Expr::StringMatch { string, regex } => {
                self.collect_strings_in_expr(string);
                self.collect_strings_in_expr(regex);
            }
            Expr::StringReplace {
                string,
                pattern,
                replacement,
            } => {
                self.collect_strings_in_expr(string);
                self.collect_strings_in_expr(pattern);
                self.collect_strings_in_expr(replacement);
            }
            Expr::StringSplit(a, b) => {
                self.collect_strings_in_expr(a);
                self.collect_strings_in_expr(b);
            }
            Expr::StringFromCharCode(e)
            | Expr::StringFromCodePoint(e)
            | Expr::StringCoerce(e)
            | Expr::TemplateStringCoerce(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::StringAt { string, index } | Expr::StringCodePointAt { string, index } => {
                self.collect_strings_in_expr(string);
                self.collect_strings_in_expr(index);
            }
            Expr::ObjectSpread { parts } => {
                for part in parts {
                    if let ObjectPart::Define(k, _) = part {
                        self.intern_string(k);
                    }
                    for e in part {
                        self.collect_strings_in_expr(e);
                    }
                }
            }
            Expr::ArraySpread(elements) => {
                for elem in elements {
                    match elem {
                        ArrayElement::Expr(e) | ArrayElement::Spread(e) => {
                            self.collect_strings_in_expr(e);
                        }
                        ArrayElement::Hole => {}
                    }
                }
            }
            Expr::ObjectKeys(e) | Expr::ObjectValues(e) | Expr::ObjectEntries(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::ObjectRest {
                object,
                exclude_keys,
            } => {
                self.collect_strings_in_expr(object);
                for k in exclude_keys {
                    self.intern_string(k);
                }
            }
            Expr::ArrayPush { value, .. } | Expr::ArrayUnshift { value, .. } => {
                self.collect_strings_in_expr(value);
            }
            Expr::ArrayPushSpread { source, .. } => {
                self.collect_strings_in_expr(source);
            }
            Expr::ArraySlice {
                array, start, end, ..
            } => {
                self.collect_strings_in_expr(array);
                self.collect_strings_in_expr(start);
                if let Some(e) = end {
                    self.collect_strings_in_expr(e);
                }
            }
            Expr::ArraySplice {
                start,
                delete_count,
                items,
                ..
            } => {
                self.collect_strings_in_expr(start);
                if let Some(dc) = delete_count {
                    self.collect_strings_in_expr(dc);
                }
                for item in items {
                    self.collect_strings_in_expr(item);
                }
            }
            Expr::ArrayJoin { array, separator } => {
                self.collect_strings_in_expr(array);
                if let Some(s) = separator {
                    self.collect_strings_in_expr(s);
                }
                self.intern_string(","); // default separator
            }
            Expr::ArrayIndexOf {
                array,
                value,
                from_index,
            }
            | Expr::ArrayIncludes {
                array,
                value,
                from_index,
            }
            | Expr::ArrayLastIndexOf {
                array,
                value,
                from_index,
            } => {
                self.collect_strings_in_expr(array);
                self.collect_strings_in_expr(value);
                if let Some(fi) = from_index {
                    self.collect_strings_in_expr(fi);
                }
            }
            Expr::ArrayMap { array, callback }
            | Expr::ArrayFilter { array, callback }
            | Expr::ArrayForEach { array, callback }
            | Expr::ArrayFind { array, callback }
            | Expr::ArrayFindIndex { array, callback }
            | Expr::ArraySort {
                array,
                comparator: callback,
            } => {
                self.collect_strings_in_expr(array);
                self.collect_strings_in_expr(callback);
            }
            Expr::ArrayReduce {
                array,
                callback,
                initial,
            }
            | Expr::ArrayReduceRight {
                array,
                callback,
                initial,
            } => {
                self.collect_strings_in_expr(array);
                self.collect_strings_in_expr(callback);
                if let Some(i) = initial {
                    self.collect_strings_in_expr(i);
                }
            }
            Expr::ArrayToSorted { array, comparator } => {
                self.collect_strings_in_expr(array);
                if let Some(c) = comparator {
                    self.collect_strings_in_expr(c);
                }
            }
            Expr::ArrayToSpliced {
                array,
                start,
                delete_count,
                items,
            } => {
                self.collect_strings_in_expr(array);
                self.collect_strings_in_expr(start);
                self.collect_strings_in_expr(delete_count);
                for item in items {
                    self.collect_strings_in_expr(item);
                }
            }
            Expr::ArrayWith {
                array,
                index,
                value,
            } => {
                self.collect_strings_in_expr(array);
                self.collect_strings_in_expr(index);
                self.collect_strings_in_expr(value);
            }
            Expr::ArrayCopyWithin {
                target, start, end, ..
            } => {
                self.collect_strings_in_expr(target);
                self.collect_strings_in_expr(start);
                if let Some(e) = end {
                    self.collect_strings_in_expr(e);
                }
            }
            Expr::ArrayFlat { array }
            | Expr::ArrayIsArray(array)
            | Expr::ArrayFrom(array, _)
            | Expr::ArrayToReversed { array } => {
                self.collect_strings_in_expr(array);
            }
            Expr::ArrayEntries(array) | Expr::ArrayKeys(array) | Expr::ArrayValues(array) => {
                self.collect_strings_in_expr(array);
            }
            Expr::ArrayFromMapped {
                iterable,
                map_fn,
                this_arg,
            } => {
                self.collect_strings_in_expr(iterable);
                self.collect_strings_in_expr(map_fn);
                if let Some(t) = this_arg {
                    self.collect_strings_in_expr(t);
                }
            }
            Expr::MapSet { map, key, value } => {
                self.collect_strings_in_expr(map);
                self.collect_strings_in_expr(key);
                self.collect_strings_in_expr(value);
            }
            Expr::MapGet { map, key }
            | Expr::MapHas { map, key }
            | Expr::MapDelete { map, key } => {
                self.collect_strings_in_expr(map);
                self.collect_strings_in_expr(key);
            }
            Expr::MapSize(e)
            | Expr::MapClear(e)
            | Expr::MapEntries(e)
            | Expr::MapKeys(e)
            | Expr::MapValues(e)
            | Expr::MapNewFromArray(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::SetNewFromArray(e)
            | Expr::SetSize(e)
            | Expr::SetClear(e)
            | Expr::SetValues(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::SetAdd { value, .. } => {
                self.collect_strings_in_expr(value);
            }
            Expr::SetHas { set, value } | Expr::SetDelete { set, value } => {
                self.collect_strings_in_expr(set);
                self.collect_strings_in_expr(value);
            }
            Expr::DateNew(args) => {
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::DateGetTime(e)
            | Expr::DateToISOString(e)
            | Expr::DateGetFullYear(e)
            | Expr::DateGetMonth(e)
            | Expr::DateGetDate(e)
            | Expr::DateGetDay(e)
            | Expr::DateGetHours(e)
            | Expr::DateGetMinutes(e)
            | Expr::DateGetSeconds(e)
            | Expr::DateGetMilliseconds(e)
            | Expr::DateGetUtcDay(e)
            | Expr::DateGetUtcFullYear(e)
            | Expr::DateGetUtcMonth(e)
            | Expr::DateGetUtcDate(e)
            | Expr::DateGetUtcHours(e)
            | Expr::DateGetUtcMinutes(e)
            | Expr::DateGetUtcSeconds(e)
            | Expr::DateGetUtcMilliseconds(e)
            | Expr::DateValueOf(e)
            | Expr::DateToDateString(e)
            | Expr::DateToTimeString(e)
            | Expr::DateToUTCString(e)
            | Expr::DateToLocaleDateString(e)
            | Expr::DateToLocaleTimeString(e)
            | Expr::DateToLocaleString(e)
            | Expr::DateGetTimezoneOffset(e)
            | Expr::DateToJSON(e)
            | Expr::DateParse(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::DateUtc(args) => {
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::DateSetUtcFullYear { date, args }
            | Expr::DateSetUtcMonth { date, args }
            | Expr::DateSetUtcDate { date, args }
            | Expr::DateSetUtcHours { date, args }
            | Expr::DateSetUtcMinutes { date, args }
            | Expr::DateSetUtcSeconds { date, args }
            | Expr::DateSetUtcMilliseconds { date, args }
            | Expr::DateSetFullYear { date, args }
            | Expr::DateSetMonth { date, args }
            | Expr::DateSetDate { date, args }
            | Expr::DateSetHours { date, args }
            | Expr::DateSetMinutes { date, args }
            | Expr::DateSetSeconds { date, args }
            | Expr::DateSetMilliseconds { date, args }
            | Expr::DateSetTime { date, args } => {
                self.collect_strings_in_expr(date);
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::ErrorNew(msg) => {
                if let Some(m) = msg {
                    self.collect_strings_in_expr(m);
                }
            }
            Expr::ErrorMessage(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::ErrorNewWithCause { message, cause } => {
                self.collect_strings_in_expr(message);
                self.collect_strings_in_expr(cause);
            }
            Expr::ErrorNewWithOptions {
                message, options, ..
            } => {
                self.collect_strings_in_expr(message);
                self.collect_strings_in_expr(options);
            }
            Expr::TypeErrorNew(m)
            | Expr::RangeErrorNew(m)
            | Expr::ReferenceErrorNew(m)
            | Expr::SyntaxErrorNew(m) => {
                self.collect_strings_in_expr(m);
            }
            Expr::AggregateErrorNew {
                errors,
                message,
                options,
            } => {
                self.collect_strings_in_expr(errors);
                self.collect_strings_in_expr(message);
                if let Some(o) = options {
                    self.collect_strings_in_expr(o);
                }
            }
            Expr::JsonParse(e) | Expr::JsonStringify(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::JsonStringifyFull(val, replacer, space) => {
                self.collect_strings_in_expr(val);
                self.collect_strings_in_expr(replacer);
                self.collect_strings_in_expr(space);
            }
            Expr::NumberCoerce(e)
            | Expr::IsNaN(e)
            | Expr::IsUndefinedOrBareNan(e)
            | Expr::IsFinite(e)
            | Expr::NumberIsNaN(e)
            | Expr::NumberIsFinite(e)
            | Expr::NumberIsInteger(e)
            | Expr::NumberIsSafeInteger(e)
            | Expr::BigIntCoerce(e)
            | Expr::EncodeURI(e)
            | Expr::DecodeURI(e)
            | Expr::EncodeURIComponent(e)
            | Expr::DecodeURIComponent(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::ParseInt { string, radix } => {
                self.collect_strings_in_expr(string);
                if let Some(r) = radix {
                    self.collect_strings_in_expr(r);
                }
            }
            Expr::ParseFloat(e) => {
                self.collect_strings_in_expr(e);
            }
            Expr::PropertyUpdate {
                object, property, ..
            } => {
                self.collect_strings_in_expr(object);
                self.intern_string(property);
            }
            Expr::IndexUpdate { object, index, .. } => {
                self.collect_strings_in_expr(object);
                self.collect_strings_in_expr(index);
            }
            Expr::SuperCall(args, _) => {
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::SuperMethodCall { method, args } => {
                self.intern_string(method);
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::NewDynamic { callee, args, .. } => {
                self.collect_strings_in_expr(callee);
                for a in args {
                    self.collect_strings_in_expr(a);
                }
            }
            Expr::FetchWithOptions {
                url,
                method,
                body,
                headers,
                headers_dynamic,
                signal,
                redirect,
            } => {
                self.collect_strings_in_expr(url);
                self.collect_strings_in_expr(method);
                self.collect_strings_in_expr(body);
                for (key, val) in headers {
                    self.intern_string(key);
                    self.collect_strings_in_expr(val);
                }
                if let Some(hd) = headers_dynamic {
                    self.collect_strings_in_expr(hd);
                }
                if let Some(s) = signal {
                    self.collect_strings_in_expr(s);
                }
                if let Some(r) = redirect {
                    self.collect_strings_in_expr(r);
                }
            }
            Expr::FetchGetWithAuth { url, auth_header } => {
                self.collect_strings_in_expr(url);
                self.collect_strings_in_expr(auth_header);
            }
            Expr::FetchPostWithAuth {
                url,
                auth_header,
                body,
            } => {
                self.collect_strings_in_expr(url);
                self.collect_strings_in_expr(auth_header);
                self.collect_strings_in_expr(body);
            }
            // The source name a guarded member is read by, and the private-name
            // bridges' arguments (`expr::private_bridge`).
            Expr::PrivateGuard {
                class_name,
                field_name,
                object,
                ..
            }
            | Expr::PrivateBrandCheck {
                class_name,
                field_name,
                object,
                ..
            } => {
                self.intern_string(field_name);
                self.intern_string(class_name);
                if let Some(stored) = super::expr::private_stored_name(expr) {
                    self.intern_string(&stored);
                }
                self.collect_strings_in_expr(object);
            }
            // Every other variant interns the strings under its children, so a
            // literal under a node without its own arm still has an id.
            _ => perry_hir::walker::walk_expr_children(expr, &mut |child| {
                self.collect_strings_in_expr(child)
            }),
        }
    }
}
