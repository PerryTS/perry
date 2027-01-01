//! The text of a TypeScript module without its types: the source that
//! `Function.prototype.toString` slices (ECMA-262 20.2.3.5).
//!
//! Types become blanks of the same length in bytes and in UTF-16 units, as
//! Node's type stripping leaves them, so every span still names its text.
//! Syntax with a meaning at run time (an enum, a parameter property) stays.

use std::ops::Range;
use swc_common::{BytePos, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The erased text, or `None` for a module that has no types.
pub(super) fn erased(source: &str, module: &ast::Module) -> Option<String> {
    let mut eraser = Eraser {
        source: source.as_bytes(),
        blanks: Vec::new(),
        written: Vec::new(),
        restricted: None,
    };
    module.visit_with(&mut eraser);
    let Eraser {
        blanks, written, ..
    } = eraser;
    if blanks.is_empty() {
        return None;
    }
    let mut text = source.as_bytes().to_vec();
    for (start, end) in blanks {
        let Some(old) = source.get(start..end) else {
            continue;
        };
        for (at, c) in old.char_indices() {
            let blank = match c {
                '\n' | '\r' | '\u{2028}' | '\u{2029}' => continue,
                _ => match c.len_utf8() {
                    1 => " ",
                    2 => "\u{a0}",
                    3 => "\u{2002}",
                    _ => " \u{feff}",
                },
            };
            text[start + at..start + at + blank.len()].copy_from_slice(blank.as_bytes());
        }
    }
    for (at, byte) in written {
        if text[at] == b' ' {
            text[at] = byte;
        }
    }
    String::from_utf8(text).ok()
}

/// The words before the name of a class member that TypeScript erases.
const MODIFIERS: [&[u8]; 7] = [
    b"public",
    b"private",
    b"protected",
    b"readonly",
    b"override",
    b"abstract",
    b"declare",
];

struct Eraser<'s> {
    source: &'s [u8],
    /// Byte ranges that become blanks.
    blanks: Vec<(usize, usize)>,
    /// Bytes that take the place of a blank.
    written: Vec<(usize, u8)>,
    /// Where the value of the last `return`, `throw` or `yield` starts.
    restricted: Option<BytePos>,
}

/// The 0-based offset of a span end. A made node has no place in the text.
fn offset(at: BytePos) -> Option<usize> {
    (at.0 as usize).checked_sub(1)
}

impl Eraser<'_> {
    fn blank(&mut self, start: usize, end: usize) {
        if start < end && end <= self.source.len() {
            self.blanks.push((start, end));
        }
    }

    fn blank_span(&mut self, span: Span) {
        if let (Some(start), Some(end)) = (offset(span.lo), offset(span.hi)) {
            self.blank(start, end);
        }
    }

    /// The first offset from `at` on that is neither a space nor a comment.
    fn token(&self, mut at: usize) -> usize {
        loop {
            let rest = self.source.get(at..).unwrap_or_default();
            at += match rest {
                [b'/', b'/', ..] => rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len()),
                [b'/', b'*', ..] => rest
                    .windows(2)
                    .skip(2)
                    .position(|pair| pair == b"*/")
                    .map_or(rest.len(), |end| end + 4),
                [b, ..] if b.is_ascii_whitespace() => 1,
                _ => return at,
            };
        }
    }

    /// Blanks the `?` or `!` that stands after the name that ends at `end`.
    fn mark_after(&mut self, end: BytePos) {
        let Some(at) = offset(end).map(|end| self.token(end)) else {
            return;
        };
        if matches!(self.source.get(at), Some(b'?' | b'!')) {
            self.blank(at, at + 1);
        }
    }

    /// Where a line that starts with the next token would continue the one
    /// that ends before `start`, a `;` keeps them apart.
    fn keep_apart(&mut self, start: usize, next: usize) {
        let before = self.source[..start].trim_ascii_end().last();
        if !matches!(before, None | Some(b';'))
            && self
                .source
                .get(next)
                .is_some_and(|byte| b"([`+-/*".contains(byte))
        {
            self.written.push((start, b';'));
        }
    }

    /// A statement or class member that is only a type.
    fn erase_whole(&mut self, span: Span) {
        let (Some(start), Some(end)) = (offset(span.lo), offset(span.hi)) else {
            return;
        };
        self.blank(start, end);
        self.keep_apart(start, self.token(end));
    }

    /// ` as T` or ` satisfies T` after an expression.
    fn erase_cast(&mut self, expr: Span, whole: Span) {
        let (Some(start), Some(end)) = (offset(expr.hi), offset(whole.hi)) else {
            return;
        };
        self.blank(start, end);
        let next = self.token(end);
        let gap = self.source.get(end..next).unwrap_or_default();
        if gap.contains(&b'\n') && matches!(self.source.get(next), Some(b'(' | b'[' | b'`')) {
            self.written.push((self.token(start), b';'));
        }
    }

    /// The modifiers between the start of a class member and its name.
    /// A `;` takes the place of the first where the line before could go on into
    /// the member: the name is computed or an operator, or it is a generator.
    fn modifiers(&mut self, node: &ast::ClassMember, decorators: &[ast::Decorator], key: Span) {
        let member = node.span();
        let start = decorators.last().map_or(member.lo, |last| last.span.hi);
        let (Some(start), Some(key)) = (offset(start), offset(key.lo)) else {
            return;
        };
        let mut first = None;
        let mut at = self.token(start);
        while at < key {
            let rest = &self.source[at..];
            let letters = rest.iter().take_while(|byte| byte.is_ascii_alphabetic());
            let length = letters.count();
            if MODIFIERS.contains(&&rest[..length]) {
                self.blank(at, at + length);
                first.get_or_insert(at);
            }
            at = self.token(at + length.max(1));
        }
        use ast::ClassMember as M;
        let (is_static, generator) = match node {
            M::Method(member) => (member.is_static, member.function.is_generator),
            M::PrivateMethod(member) => (member.is_static, member.function.is_generator),
            M::ClassProp(member) => (member.is_static, false),
            _ => (false, false),
        };
        let name = self.source.get(key..).unwrap_or_default();
        let letters = name.iter().take_while(|byte| byte.is_ascii_alphabetic());
        let word = &name[..letters.count()];
        let operator = word == b"in" || word == b"instanceof";
        let open = !is_static && (generator || operator || name.starts_with(b"["));
        if let Some(first) = first.filter(|_| open) {
            self.written.push((first, b';'));
        }
    }

    /// The `?` after an object or array pattern whose last element ends at
    /// `inner`.
    fn pattern_mark(&mut self, inner: BytePos, span: Span, ty: Option<&ast::TsTypeAnn>) {
        let end = ty.map_or(span.hi, |ty| ty.span.lo);
        if let Some(mark) = self.last_token(inner, end, b"?") {
            self.blank(mark.start, mark.end);
        } else if ty.is_none() {
            self.mark_after(span.hi);
        }
    }

    /// `word` where it is the last token between `from` and `end`. The text
    /// between them has no string: a caller starts after the last node.
    fn last_token(&self, from: BytePos, end: BytePos, word: &[u8]) -> Option<Range<usize>> {
        let end = offset(end)?;
        let mut at = self.token(offset(from)?);
        let mut last = at..at;
        while at < end {
            let rest = &self.source[at..];
            let letters = rest.iter().take_while(|byte| byte.is_ascii_alphabetic());
            last = at..at + letters.count().max(1);
            at = self.token(last.end);
        }
        (self.source.get(last.clone()) == Some(word)).then_some(last)
    }

    /// Whether a line ends between two offsets.
    fn breaks_line(&self, start: usize, end: usize) -> bool {
        let text = self.source.get(start..end);
        text.is_some_and(|text| text.contains(&b'\n'))
    }

    /// A line that ends inside the erased type parameters would end a `return`
    /// or part `async` from its `(`: the `(` takes the place of the `<`.
    fn join_parameters(&mut self, node: &ast::ArrowExpr) {
        let restricted = node.is_async || self.restricted == Some(node.span.lo);
        if let (Some(ty), true) = (&node.type_params, restricted)
            && let (Some(start), Some(end)) = (offset(ty.span.lo), offset(ty.span.hi))
            && let paren = self.token(end)
            && self.source.get(paren) == Some(&b'(')
            && self.breaks_line(start, paren)
        {
            self.blank(paren, paren + 1);
            self.written.push((start, b'('));
        }
    }
}

/// Where a parameter ends, with its type.
fn pattern_end(pattern: &ast::Pat) -> BytePos {
    let ty = match pattern {
        ast::Pat::Ident(name) => &name.type_ann,
        ast::Pat::Array(array) => &array.type_ann,
        ast::Pat::Object(object) => &object.type_ann,
        ast::Pat::Rest(rest) => &rest.type_ann,
        ast::Pat::Assign(_) | ast::Pat::Invalid(_) | ast::Pat::Expr(_) => &None,
    };
    let end = pattern.span().hi;
    ty.as_ref().map_or(end, |ty| end.max(ty.span.hi))
}

/// Where a name ends: the span of a binding can reach over its type.
fn name_end(name: &ast::Ident) -> BytePos {
    name.span
        .hi
        .min(name.span.lo + BytePos(name.sym.len() as u32))
}

impl Visit for Eraser<'_> {
    fn visit_ts_type_ann(&mut self, node: &ast::TsTypeAnn) {
        self.blank_span(node.span);
    }

    fn visit_ts_type_param_decl(&mut self, node: &ast::TsTypeParamDecl) {
        self.blank_span(node.span);
    }

    fn visit_ts_type_param_instantiation(&mut self, node: &ast::TsTypeParamInstantiation) {
        self.blank_span(node.span);
    }

    fn visit_ts_as_expr(&mut self, node: &ast::TsAsExpr) {
        node.expr.visit_with(self);
        self.erase_cast(node.expr.span(), node.span);
    }

    fn visit_ts_const_assertion(&mut self, node: &ast::TsConstAssertion) {
        node.expr.visit_with(self);
        self.erase_cast(node.expr.span(), node.span);
    }

    fn visit_ts_satisfies_expr(&mut self, node: &ast::TsSatisfiesExpr) {
        node.expr.visit_with(self);
        self.erase_cast(node.expr.span(), node.span);
    }

    fn visit_ts_non_null_expr(&mut self, node: &ast::TsNonNullExpr) {
        node.expr.visit_with(self);
        self.blank_span(Span::new(node.span.hi - BytePos(1), node.span.hi));
    }

    fn visit_ts_type_assertion(&mut self, node: &ast::TsTypeAssertion) {
        self.blank_span(Span::new(node.span.lo, node.expr.span().lo));
        node.expr.visit_with(self);
    }

    fn visit_binding_ident(&mut self, node: &ast::BindingIdent) {
        if node.id.optional {
            self.mark_after(name_end(&node.id));
        }
        node.type_ann.visit_with(self);
    }

    fn visit_object_pat(&mut self, node: &ast::ObjectPat) {
        if node.optional {
            let last = node.props.last().map(|prop| prop.span().hi);
            let inner = last.unwrap_or(node.span.lo + BytePos(1));
            self.pattern_mark(inner, node.span, node.type_ann.as_deref());
        }
        node.visit_children_with(self);
    }

    fn visit_array_pat(&mut self, node: &ast::ArrayPat) {
        if node.optional {
            let last = node
                .elems
                .iter()
                .flatten()
                .last()
                .map(|element| element.span().hi);
            let inner = last.unwrap_or(node.span.lo + BytePos(1));
            self.pattern_mark(inner, node.span, node.type_ann.as_deref());
        }
        node.visit_children_with(self);
    }

    fn visit_var_declarator(&mut self, node: &ast::VarDeclarator) {
        if let (true, ast::Pat::Ident(name)) = (node.definite, &node.name) {
            self.mark_after(name_end(&name.id));
        }
        node.visit_children_with(self);
    }

    fn visit_ts_this_param(&mut self, node: &ast::TsThisParam) {
        let (Some(start), Some(end)) = (offset(node.span.lo), offset(node.span.hi)) else {
            return;
        };
        let next = self.token(end);
        let comma = self.source.get(next) == Some(&b',');
        self.blank(start, if comma { next + 1 } else { end });
    }

    fn visit_arrow_expr(&mut self, node: &ast::ArrowExpr) {
        node.visit_children_with(self);
        self.join_parameters(node);
        // `=>` has to stand on the line of the `)` before it.
        if let Some(ty) = &node.return_type
            && let after = node
                .type_params
                .as_ref()
                .map_or(node.span.lo, |ty| ty.span.hi)
            && let after = node.params.last().map_or(after, pattern_end)
            && let Some(paren) = self.last_token(after, ty.span.lo, b")")
            && let Some(end) = offset(ty.span.hi)
            && self.breaks_line(paren.end, end)
        {
            self.blank(paren.start, paren.end);
            self.written.push((end - 1, b')'));
        }
    }

    fn visit_return_stmt(&mut self, node: &ast::ReturnStmt) {
        self.restricted = node.arg.as_ref().map(|value| value.span().lo);
        node.visit_children_with(self);
    }

    fn visit_throw_stmt(&mut self, node: &ast::ThrowStmt) {
        self.restricted = Some(node.arg.span().lo);
        node.visit_children_with(self);
    }

    fn visit_yield_expr(&mut self, node: &ast::YieldExpr) {
        self.restricted = node.arg.as_ref().map(|value| value.span().lo);
        node.visit_children_with(self);
    }

    fn visit_decl(&mut self, node: &ast::Decl) {
        let is_type = match node {
            ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => true,
            ast::Decl::Fn(function) => function.declare || function.function.body.is_none(),
            ast::Decl::Class(class) => class.declare,
            ast::Decl::Var(var) => var.declare,
            ast::Decl::TsEnum(node) => node.declare,
            ast::Decl::TsModule(node) => node.declare,
            ast::Decl::Using(_) => false,
        };
        if is_type {
            self.erase_whole(node.span());
        } else {
            node.visit_children_with(self);
        }
    }

    fn visit_class(&mut self, node: &ast::Class) {
        if node.is_abstract {
            // The span of an exported class starts at `class`.
            let start = offset(node.span.lo).filter(|start| {
                let text = self.source.get(*start..);
                text.is_some_and(|text| text.starts_with(b"abstract"))
            });
            if let Some(start) = start {
                self.blank(start, start + b"abstract".len());
            }
        }
        if let (Some(first), Some(last)) = (node.implements.first(), node.implements.last())
            && let after = node
                .type_params
                .as_ref()
                .map_or(node.span.lo, |ty| ty.span.hi)
            && let after = node
                .super_class
                .as_ref()
                .map_or(after, |parent| parent.span().hi)
            && let after = node
                .super_type_params
                .as_ref()
                .map_or(after, |ty| ty.span.hi)
            && let Some(word) = self.last_token(after, first.span.lo, b"implements")
            && let Some(end) = offset(last.span.hi)
        {
            self.blank(word.start, end);
        }
        node.visit_children_with(self);
    }

    fn visit_class_member(&mut self, node: &ast::ClassMember) {
        use ast::ClassMember as M;
        let is_type = match node {
            M::Constructor(member) => member.body.is_none(),
            M::Method(member) => member.function.body.is_none(),
            M::PrivateMethod(member) => member.function.body.is_none(),
            M::ClassProp(member) => member.declare || member.is_abstract,
            M::AutoAccessor(member) => member.is_abstract,
            M::TsIndexSignature(_) => true,
            M::PrivateProp(_) | M::StaticBlock(_) | M::Empty(_) => false,
        };
        if is_type {
            return self.erase_whole(node.span());
        }
        let (key, decorators, marked): (Span, &[ast::Decorator], bool) = match node {
            M::Constructor(member) => (member.key.span(), &[], false),
            M::Method(member) => (
                member.key.span(),
                &member.function.decorators,
                member.is_optional,
            ),
            M::PrivateMethod(member) => (
                member.key.span,
                &member.function.decorators,
                member.is_optional,
            ),
            M::ClassProp(member) => (
                member.key.span(),
                &member.decorators,
                member.is_optional || member.definite,
            ),
            M::PrivateProp(member) => (
                member.key.span,
                &member.decorators,
                member.is_optional || member.definite,
            ),
            M::AutoAccessor(member) => (member.key.span(), &member.decorators, member.definite),
            M::TsIndexSignature(_) | M::StaticBlock(_) | M::Empty(_) => {
                return node.visit_children_with(self);
            }
        };
        self.modifiers(node, decorators, key);
        if marked {
            self.mark_after(key.hi);
        }
        node.visit_children_with(self);
    }
}

#[cfg(test)]
mod tests {
    fn erased(source: &str) -> String {
        let module = perry_parser::parse_typescript(source, "erased.ts").expect("parse");
        super::erased(source, &module).unwrap_or_else(|| source.to_string())
    }

    /// Each text beside what Node's `stripTypeScriptTypes` makes of it.
    #[test]
    fn types_become_blanks_as_node_leaves_them() {
        for (source, text) in [
            (
                r#"class P<T> extends Q<T> implements A, B<T> { private readonly x: number = 1; y?: string; z!: T; static override async m?(a?: T): Promise<void> {} }"#,
                r#"class P    extends Q                       {                  x         = 1; y         ; z    ; static          async m (a    )                {} }"#,
            ),
            (
                r#"function f(this: X, a: number, b?: string): asserts a is 1 { return b! as any; }"#,
                r#"function f(         a        , b         )                 { return b        ; }"#,
            ),
            (
                r#"const g = <T,>(a: T, { b }: { b: T } = {} as any): T => a satisfies T;"#,
                r#"const g =     (a   , { b }           = {}       )    => a            ;"#,
            ),
            (
                "const h = async <T,>(a: Map<string, T[]>): Promise<T> => a.get(\"\u{e9}\")!;",
                "const h = async     (a                  )             => a.get(\"\u{e9}\") ;",
            ),
            (
                r#"abstract class C { abstract a: number; declare b: string; [k: string]: any; abstract m(): void; n(): void; n(x?: any) {} protected get v(): number { return 1; } }"#,
                r#"         class C {                                                                                         n(x      ) {}           get v()         { return 1; } }"#,
            ),
            (
                r#"class D { x = 1 as number
  ["y"] = 1
  public ["z"] = 2
  private *w() {} }"#,
                r#"class D { x = 1 ;        
  ["y"] = 1
  ;      ["z"] = 2
  ;       *w() {} }"#,
            ),
            (
                r#"function k() { let a = b as T
  (c)()
  type Q = 1
  c.at(0) }"#,
                r#"function k() { let a = b ;   
  (c)()
            
  c.at(0) }"#,
            ),
            (
                r#"const l = (a: number): {
  b: number
} => ({ b: a });"#,
                r#"const l = (a            
           
) => ({ b: a });"#,
            ),
            (
                "function o(x: \"\u{f1}\u{6f22}\u{1f600}\", /* keep */ y /* k */ ? : number) { interface I { a: 1 } return new Map<string, I>(), fn<I>(x), tag<I>`a`; }",
                "function o(x   \u{a0}\u{2002} \u{feff} , /* keep */ y /* k */           ) {                      return new Map           (), fn   (x), tag   `a`; }",
            ),
            (
                r#"function p(a: string): void; function p(a: any) { for (const b of a as any[]) { let c!: number; } }"#,
                r#"                             function p(a     ) { for (const b of a         ) { let c         ; } }"#,
            ),
            (
                r#"class E { #a: number = 1; private static readonly b = 2; declare; readonly; static public = 3; accessor c: number = 1; private async *d() {} private static *e() {} private get [1]() { return 1; } }"#,
                r#"class E { #a         = 1;         static          b = 2; declare; readonly; static public = 3; accessor c         = 1; ;       async *d() {}         static *e() {} ;       get [1]() { return 1; } }"#,
            ),
            (
                r#"const q = { m<T>(this: Foo, a: T): T { return a; }, get r(): number { return 1; } };"#,
                r#"const q = { m   (           a   )    { return a; }, get r()         { return 1; } };"#,
            ),
            (
                r#"try { a() } catch (e: unknown) { (e as Error).message; x = y as T; }"#,
                r#"try { a() } catch (e         ) { (e         ).message; x = y     ; }"#,
            ),
            (
                r#"abstract class F extends G.H<number> { constructor(a: string); constructor(a?: any) { super(a!) } }"#,
                r#"         class F extends G.H         {                         constructor(a      ) { super(a ) } }"#,
            ),
            (
                r#"const m = ((a, b: number, ...rest: string[]) => <const,>(x?: [number]) => { return (x!)[0]!.y!; }) as unknown as F;"#,
                r#"const m = ((a, b        , ...rest          ) =>         (x           ) => { return (x )[0] .y ; })                ;"#,
            ),
        ] {
            assert_eq!(erased(source), text);
            assert_eq!(erased(source).len(), source.len());
        }
    }

    #[test]
    fn what_is_left_keeps_its_meaning_over_line_ends() {
        for (source, text) in [
            (
                "const f = async <\nT,\n>(x: T) => x",
                "const f = async (\n  \n  x   ) => x",
            ),
            (
                "function f(){ return <\nT,\n>(x: T) => x }",
                "function f(){ return (\n  \n  x   ) => x }",
            ),
            (
                "const f = (x: number)\n: number => 1",
                "const f = (x         \n       ) => 1",
            ),
            (
                "a = {}\ntype Q = 1\n[b] = [1]",
                "a = {}\n;         \n[b] = [1]",
            ),
            (
                "class A { readonly in = 1; readonly instanceof = 2; static readonly in = 1; }",
                "class A { ;        in = 1; ;        instanceof = 2; static          in = 1; }",
            ),
        ] {
            assert_eq!(erased(source), text);
        }
    }

    #[test]
    fn comments_between_the_tokens_of_a_type_change_nothing() {
        for (source, text) in [
            (
                r#"class C implements /* hi */ I { x: number = 1; }"#,
                r#"class C                       { x         = 1; }"#,
            ),
            (
                r#"class C<T> extends B<T> /* a */ implements // b
 I /* c */, J<T> /* d */ { }"#,
                r#"class C    extends B    /* a */                
                 /* d */ { }"#,
            ),
            (
                r#"function f({ b = "?" /* , */ } /* x */ ? /* y */ : any, [c, , ] /* ? */ ?: any) {}"#,
                r#"function f({ b = "?" /* , */ } /* x */   /* y */      , [c, , ] /* ? */       ) {}"#,
            ),
            (
                r#"const f = (a = ")", b: ")" /* ) */) /* ( */ : /* t */ {
 b: 1 } => a;"#,
                r#"const f = (a = ")", b      /* ) */  /* ( */            
      ) => a;"#,
            ),
            (
                r#"const g = async <T,>( /* none */ ) /* c */ : Promise<{
 a: T }> => 1;"#,
                r#"const g = async     ( /* none */   /* c */            
       ) => 1;"#,
            ),
            (
                r#"abstract /* c */ class D { private /* p */ readonly /* r */ x /* q */ ? /* s */ : number; }"#,
                r#"         /* c */ class D {         /* p */          /* r */ x /* q */   /* s */         ; }"#,
            ),
            (
                r#"let a = b /* 1 */ as /* 2 */ T /* 3 */, c = d /* 4 */ !;"#,
                r#"let a = b                      /* 3 */, c = d /* 4 */  ;"#,
            ),
        ] {
            assert_eq!(erased(source), text);
        }
    }

    /// Node joins these two lines into one call.
    #[test]
    fn a_type_between_two_lines_keeps_them_apart() {
        let source = "function f() { a\n type Q = 1;\n (b)() }";
        assert_eq!(erased(source), "function f() { a\n ;          \n (b)() }");
    }

    #[test]
    fn a_text_without_types_is_not_copied() {
        let source = "function f(a) { return a ? [a] : {}; }";
        let module = perry_parser::parse_typescript(source, "erased.ts").expect("parse");
        assert!(super::erased(source, &module).is_none());
    }
}
