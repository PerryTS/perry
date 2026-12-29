//! The return target of a constructor body lowered into its `new` site.

/// One in-flight inline-constructor return target. See
/// `FnCtx::inline_ctor_return`.
#[derive(Clone)]
pub(crate) struct InlineCtorReturn {
    /// `alloca` (as `%name`) holding the constructed instance, overwritten by
    /// an explicit `return <object>` (spec return-override). Loaded as the
    /// `new`-expression's value after the body's `after_label` block.
    pub result_slot: String,
    /// Label of the block that follows the inlined constructor body. Every
    /// `return` inside the body branches here instead of emitting `ret`.
    pub after_label: String,
    /// True for a derived class (`class X extends Y`). A derived ctor that
    /// `return`s a non-object, non-undefined value throws a TypeError; a base
    /// ctor silently ignores it and keeps `this`.
    pub is_derived: bool,
    /// Object model step 2c: the body's run of family stores in flight
    /// (`layout_read::family_run_plan`); every statement that is not a
    /// `this.k = v` store ends it.
    pub family_run: Option<crate::expr::layout_read::FamilyRun>,
    /// A parent constructor has completed in this body, so `this` may be an
    /// object that it returned, of any class.
    pub this_replaced: bool,
    /// A run store whose value is `this.k.bind(...)` arms this (`Some(None)`);
    /// the bind call's lowering records whether the builtin ran
    /// (`function_bind::emit_bind_call`).
    pub bind_watch: Option<Option<String>>,
}
