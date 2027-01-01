//! HIR (High-level Intermediate Representation) definitions
//!
//! The HIR is a typed, lowered representation of TypeScript that is
//! easier to compile to native code than the raw AST.
//!
//! This module was a single ~3,000-line file until it was split into the
//! topical submodules below. External crates pattern-match on every
//! variant of the public enums, so the surface is preserved verbatim and
//! re-exported here with explicit names — `use perry_hir::ir::*;` and
//! `use perry_hir::ir::Foo;` continue to work unchanged.

mod function_source_location;
mod indexed_module_source;
pub use function_source_location::FunctionSourceLocation;
mod native_function_source;
pub use native_function_source::{
    NativeFunctionDerivation, NativeFunctionSource, NativeFunctionTransform,
};
mod constants;
mod decl;
mod erased_source;
mod export_names;
pub use export_names::{
    default_import_binds_namespace, module_exports_name, module_exports_only_type,
};
mod expr;
mod module;
mod object_literal;
mod ops;
mod source_text;
mod stmt;
mod tool;
mod widget;

// ---- constants.rs ----
pub(crate) use constants::erase_current_module_types;
pub use constants::{
    ClassId, EnumId, EnvDefine, InterfaceId, ModuleInitKind, ModuleKind, NATIVE_MODULES,
    NODE_BUILTIN_MODULES, PosixCredentialKind, TYPED_ARRAY_KIND_BIGINT64,
    TYPED_ARRAY_KIND_BIGUINT64, TYPED_ARRAY_KIND_FLOAT16, TYPED_ARRAY_KIND_FLOAT32,
    TYPED_ARRAY_KIND_FLOAT64, TYPED_ARRAY_KIND_INT8, TYPED_ARRAY_KIND_INT16,
    TYPED_ARRAY_KIND_INT32, TYPED_ARRAY_KIND_UINT8, TYPED_ARRAY_KIND_UINT8_CLAMPED,
    TYPED_ARRAY_KIND_UINT16, TYPED_ARRAY_KIND_UINT32, TypeAliasId,
    clear_allow_dynamic_stdlib_packages, clear_compile_packages_override,
    clear_current_module_source, clear_env_defines, clear_precompile_state,
    current_module_function_location, current_module_has_allow_dynamic_at, current_module_line_at,
    current_module_source_mentions_global_this, current_module_source_range,
    current_module_source_slice, determine_module_kind, dynamic_stdlib_allowed_for_package,
    env_define_lookup, is_compile_package_override, is_native_module,
    is_native_module_with_externals, is_node_builtin_module, package_name_for_source_path,
    precompile_capture_enabled, precompile_result_at, refuse_dynamic_stdlib_dispatch_enabled,
    requires_stdlib, set_allow_dynamic_stdlib_packages, set_compile_packages_override,
    set_current_module_source, set_env_defines, set_precompile_capture, set_precompile_results,
    set_refuse_dynamic_stdlib_dispatch, typed_array_kind_for_name,
};
pub use constants::{is_bare_prefix_only_builtin, is_native_module_specifier};
// Its own statement so adding it did not reflow the list above (#10894).
pub use constants::is_buffer_backed_builtin_name;
pub use constants::{
    is_error_builtin_name, is_name_keyed_builtin_parent, is_other_builtin_constructor_name,
};

// ---- module.rs ----
pub use module::{
    BrowserCodeType, ClassFamilySyntax, FunctionSourceMetadata, LocalSourceSpan, Module,
    ModuleRequest, NativeModuleFacts, program_is_cjs_closed,
};
pub use source_text::SourceText;

// ---- tool.rs ----
pub use tool::{
    APPLE_SEARCH_SCHEMA, TOOL_GENERATED_KEYS, ToolDecl, ToolParam, tool_json_type,
    tool_result_nullable, tools_manifest, tools_markdown, tools_mcp_schema,
};

// ---- widget.rs ----
pub use widget::{
    GaugeStyle, WidgetConditionOp, WidgetConfigParam, WidgetConfigParamType, WidgetDecl,
    WidgetFieldType, WidgetFont, WidgetFormatArg, WidgetFormatCall, WidgetFormatExpr,
    WidgetModifier, WidgetNode, WidgetPlaceholderValue, WidgetStackKind, WidgetTemplatePart,
    WidgetTextContent,
};

// ---- decl.rs ----
pub use decl::{
    ARRAY_PATTERN_PARAM_PREFIX, ATOM_MAX_BYTES, ArgumentsObjectMeta, CJS_RECORD_EXPORT, Class,
    ClassComputedMember, ClassComputedMemberKind, ClassField, ClassFieldOrigin,
    DECLARED_KEYS_CLASS_PREFIX, DECLARED_KEYS_OBJECT_CLASS_PREFIX, Decorator, Enum, EnumMember,
    EnumValue, Export, Function, Global, Import, ImportSpecifier, Interface, InterfaceMethod,
    InterfaceProperty, OBJECT_PATTERN_PARAM_PREFIX, Param, TypeAlias, TypeAugmentation, TypeExport,
    WebStreamBase, expected_argument_count, is_cjs_record_export, key_is_atom, literal_layout_key,
    native_parent_holder,
};

// ---- stmt.rs ----
pub use stmt::{CatchClause, CopiedFrame, Stmt, SwitchCase};

// ---- expr.rs ----
pub use expr::{
    ArrayBirthLayout, ArrayLikeSource, BirthLayout, BoxedPrimitiveKind, ClassFreshStaticInit, Expr,
    ObjectPart, PathWin32Method, ProcessStdinLifecycleMethod, ValueKinds, WithSetFallback,
};

// ---- ops.rs ----
pub use ops::{ArrayElement, BinaryOp, CallArg, CompareOp, LogicalOp, UnaryOp, UpdateOp};
