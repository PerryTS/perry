use crate::*;

/// Emit an ArkUI expression for a perry/ui widget call. Returns the inner
/// `build()`-block content (no wrapping component). `depth` controls
/// indentation when emitting nested children.
///
/// Unrecognized widgets degrade to a comment + a placeholder Text — never
/// errors out, since emit-time errors would leave the user without any UI.
pub(crate) fn emit_widget(
    expr: &Expr,
    depth: usize,
    walk: &mut HarvestWalk<'_>,
    // `outer_local_hint` is set when the caller already knows the
    // top-level LocalId we're emitting for — used by recursive calls
    // from emit_stack into a child position that may itself be a
    // LocalGet of another widget local. Always None at the entry point.
    outer_local_hint: Option<LocalId>,
) -> String {
    // Issue #408 — extract LocalId hint before resolving so we can later
    // look up procedural mutations recorded against this widget binding.
    // `outer_local_hint` overrides nothing: if expr is itself a LocalGet,
    // its id wins over a caller-supplied hint.
    let local_hint = match expr {
        Expr::LocalGet(id) => Some(*id),
        _ => outer_local_hint,
    };
    // Phase 2 v6 — `state.text()` shape: Expr::Call { callee: PropertyGet
    // { obj: LocalGet(state_id), property: "text" }, args: [] } where
    // state_id is in the registry. Emit a reactive Text using the
    // registered synth_id + initial value (uses the v3.2 path).
    if let Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } = expr
        && args.is_empty()
        && let Expr::PropertyGet {
            object, property, ..
        } = callee.as_ref()
        && property == "text"
        && let Expr::LocalGet(state_id) = object.as_ref()
        && let Some(binding) = walk.state_registry.get(state_id)
    {
        walk.text_slots.push(TextSlot {
            original_id: binding.synth_id.clone(),
            field_id: sanitize_text_id(&binding.synth_id),
            initial: binding.initial_str.clone(),
        });
        return format!(
            "Text(this.text_{}).fontSize(20)",
            sanitize_text_id(&binding.synth_id)
        );
    }
    let resolved = resolve(expr, walk.bindings);
    match &resolved {
        Expr::NativeMethodCall {
            module: m,
            method,
            args,
            ..
        } if m == "perry/ui" => {
            let core = match method.as_str() {
                "Text" => emit_text(
                    args,
                    &mut walk.text_slots,
                    &walk.arkts_locals,
                    walk.bindings,
                ),
                // Only its text: a second string is Text's reactive id, not an href.
                "Link" => emit_text(
                    &args[..args.len().min(1)],
                    &mut walk.text_slots,
                    &walk.arkts_locals,
                    walk.bindings,
                ),
                "VStack" => emit_stack("Column", args, depth, walk, local_hint),
                "HStack" => emit_stack("Row", args, depth, walk, local_hint),
                "Button" => emit_button(args, &mut walk.callbacks),
                "TextField" => emit_textfield(args, &mut walk.callbacks),
                "Toggle" => emit_toggle(args, &mut walk.callbacks),
                "Slider" => emit_slider(args, &mut walk.callbacks),
                "Spacer" => "Blank()".to_string(),
                "Divider" => "Divider()".to_string(),
                "Label" => emit_text(
                    &args[..args.len().min(1)],
                    &mut walk.text_slots,
                    &walk.arkts_locals,
                    walk.bindings,
                ),
                "Image" | "ImageFile" => emit_image(args, walk.bindings),
                "ScrollView" => emit_scrollview(args, depth, walk, local_hint),
                "LazyVStack" => emit_lazy_vstack(args, depth, walk),
                "Picker" => emit_picker(args, &mut walk.callbacks),
                "WheelPicker" | "RadioGroup" => emit_wheel_picker(args, &mut walk.callbacks),
                // Issue #475 — Combobox(initial, onChange) maps to ArkUI
                // Select. Runtime-added items (`comboboxAddItem`) are
                // currently not folded into the static options array;
                // the emitted Select shows the `initial` value as its
                // only option. Tracked for v1.1 follow-up.
                "Combobox" => emit_combobox(args, &mut walk.callbacks),
                // Issue #478 — RichTextEditor(width, height, onChange)
                // maps to ArkUI RichEditor. HTML round-trip + per-span
                // bold/italic/underline toggles are #478 v1.1.
                "RichTextEditor" => emit_richtexteditor(args, &mut walk.callbacks),
                // Issue #481 — Calendar(year, month, onChange) maps to
                // ArkUI's CalendarPicker. Per the #481 v1 brief, the
                // picker variant is simpler than the full Calendar
                // (which would need a builder for cell rendering).
                "Calendar" => emit_calendar(args, &mut walk.callbacks),
                // Issue #4772 — DatePicker(year, month, onChange) maps to
                // ArkUI's native DatePicker (compact field complement to
                // Calendar's CalendarPicker grid).
                "DatePicker" => emit_date_picker(args, &mut walk.callbacks),
                "ProgressView" => emit_progressview(args),
                "Section" | "Disclosure" => emit_section(args, depth, walk, local_hint),
                // Phase 2 v12 widgets.
                "Tabs" => emit_tabs(args, depth, walk),
                "Modal" | "Dialog" => emit_modal(args, &mut walk.callbacks),
                "Menu" | "ContextMenu" => emit_menu(args, &mut walk.callbacks),
                "Grid" => emit_grid(args, depth, walk),
                // Phase 2 v11: state-driven multi-page nav.
                "NavStack" => emit_nav_stack(args, depth, walk),
                // Issue #669 — Chart(kind, w, h) → ArkUI Canvas with the
                // mutator-folded data baked into the draw closure.
                "Chart" => emit_chart(
                    args,
                    walk.bindings,
                    walk.mutations,
                    local_hint,
                    &mut walk.extras,
                ),
                // Issue #670 — TreeView(root, onSelect) → ArkUI List with
                // a recursive flatten over a static node graph + @State
                // expanded/selected fields.
                "TreeView" => emit_treeview(
                    args,
                    walk.bindings,
                    &mut walk.callbacks,
                    walk.mutations,
                    &mut walk.extras,
                ),
                // Issue #670 — TreeNode(id, label) is a node-graph
                // builder, not a renderable widget. Its only legal
                // appearance in the widget tree is as a TreeView's
                // first arg (handled above). Falling here means the
                // user used TreeNode in an unsupported position —
                // emit a comment + placeholder so the build still works.
                "TreeNode" => "// TreeNode used outside TreeView's first arg — not renderable\n\
                     Text('[TreeNode misplaced]').fontSize(14).fontColor('#888888')"
                    .to_string(),
                other => format!(
                    "// unsupported perry/ui widget: {} (Phase 2 v12)\n\
                     Text('[unsupported: {}]').fontSize(16).fontColor('#888888')",
                    other, other
                ),
            };
            // Phase 2 v5: detect a trailing StyleProps object and append
            // its modifier chain. Disambiguates Text's 2nd-arg id-vs-style
            // by checking whether the last arg is an object (style) or a
            // plain string (id) — Text("hi", "id") leaves args.last() as
            // a String which extract_style_object returns None for.
            let style_props = args
                .last()
                .and_then(|a| extract_style_object(a, walk.classes));
            let mut out = if let Some(props) = style_props {
                let modifiers = emit_style_modifiers(&props);
                if !modifiers.is_empty() {
                    format!("{}{}", core, modifiers)
                } else {
                    core
                }
            } else {
                core
            };
            // Issue #408 — append modifier mutations recorded against this
            // widget local. Stack/ScrollView/Section emitters fold AddChild
            // / SetScrollChild / ClearChildren mutations into their bodies
            // directly (see those functions); Modifier mutations are
            // append-only and apply to *every* widget kind so we handle
            // them here unconditionally.
            if let Some(id) = local_hint
                && let Some(muts) = walk.mutations.get(&id)
            {
                out.push_str(&emit_modifier_mutations(muts));
            }
            out
        }
        // Phase 2 v5: ForEach via array.map. When a widget position
        // contains `array.map(item => widgetExpr)`, lower it to ArkUI's
        // ForEach with the closure body emitted in a fresh local-scope
        // env where the closure's param resolves to `__item`.
        Expr::ArrayMap { array, callback } => emit_for_each(array, callback, depth, walk),
        // Issue #408 follow-up — ternary `cond ? thenWidget : elseWidget`
        // (HIR `Expr::Conditional`). Mango's pattern:
        //
        //     const toolbarRow = mobile
        //       ? HStack(10, [...mobileChildren])
        //       : HStack(10, [...desktopChildren]);
        //
        // Try to const-fold the condition first — if it resolves to a
        // literal bool, emit the corresponding branch unconditionally.
        // If the condition involves runtime values (function calls,
        // unresolved props), we can't reliably pick — default to the
        // then-branch (the heuristic that picks the "primary" / first-
        // listed case, matching what users typically write first).
        // Without this arm Conditional widget refs fell through to
        // `[unrecognized body]` even though both branches are real
        // widget calls the harvest CAN emit.
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            let folded = evaluate_condition(condition, walk.bindings, &HashMap::new());
            let chosen = match folded {
                Some(false) => else_expr,
                _ => then_expr, // true OR unresolved → take the then-branch
            };
            emit_widget(chosen, depth, walk, local_hint)
        }
        _ => "// unrecognized body expression (must be a perry/ui widget call)\n\
             Text('[unrecognized body]').fontSize(16).fontColor('#888888')"
            .to_string(),
    }
}
