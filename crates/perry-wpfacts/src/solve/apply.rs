//! Applying a constraint to a node's new tokens: `apply_inner` dispatches
//! each `Cons` to the rule group that owns it.

use super::*;

mod calls;
mod define;
mod filters;
mod keyed;
mod loads;
mod ops;
mod proto;
mod strings;

impl Model {
    pub(super) fn apply_inner(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        // A read runs in its access's region (ACCREGION); any other rule in
        // none of its own (`Model::read_region`: THROWN).
        let outer = std::mem::replace(&mut self.load_region, c.read_region());
        // Rule R-KEY-OBJECT: the one place a rule of a computed key (read,
        // call, own read, store, define, delete) takes its key objects.
        let rest;
        let toks = match c.converts_key_at(n)
            && (!toks.is_empty() || self.objkey_routed(n))
            && !self.key_object_sabotage
            && !self.to_prim_ret_nodes.contains(&n)
        {
            true => {
                rest = self.key_objects(n, c, toks);
                Tokens::Slice(&rest)
            }
            false => toks,
        };
        let uncovered;
        let toks = match self.beside_top_sites(n, c, toks) {
            Some(kept) => {
                uncovered = kept;
                Tokens::Slice(&uncovered)
            }
            None => toks,
        };
        self.apply_rule(n, c, toks, prim);
        self.load_region = outer;
    }

    /// Rule R-SITE-TOKEN: is `t` in node `n` a native that runs source text,
    /// kept only because `escaped_beside_top` spares it (`Model::source_text_bits`)?
    /// ⊤ stands beside it and unknown code may write it: it is that ⊤.
    pub(super) fn site_only(&self, n: NodeId, t: Tok) -> bool {
        token_bit(&self.source_text_bits, t)
            && token_bit(&self.esc_writer_bits, t)
            && self.nodes[n as usize].pts.contains_tok(TOP)
    }

    /// Rule R-SITE-TOKEN: `toks` without the natives of [`Self::site_only`],
    /// `None` when there are none. A call or construct rule states the site
    /// each of them is there (`builtins::source_text_site`) and takes nothing
    /// else from it. That is sound for every rule: ⊤ is in the same node, so
    /// the same rule runs on ⊤, and what it derives there (the unknown
    /// callee's result, throws and escapes, the unknown receiver's members,
    /// the ⊤ a filter passes on) holds for any value unknown code has, this
    /// native included. A key rule may be given one value to stand for the
    /// whole set (`key_replay_memo`): there the native is read as the ⊤ it is.
    fn beside_top_sites(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>) -> Option<Vec<Tok>> {
        if self.source_text_bits.is_empty() || !self.nodes[n as usize].pts.contains_tok(TOP) {
            return None;
        }
        let is_site = |m: &Self, t: Tok| {
            token_bit(&m.source_text_bits, t) && token_bit(&m.esc_writer_bits, t)
        };
        if !toks.iter().any(|&t| is_site(self, t)) {
            return None;
        }
        let key = c.converts_key_at(n);
        let mut kept = Vec::with_capacity(toks.len());
        let mut sites = Vec::new();
        for &t in toks {
            if !is_site(self, t) {
                kept.push(t);
                continue;
            }
            if key && kept.first() != Some(&TOP) {
                kept.insert(0, TOP);
            }
            sites.extend(builtins::source_text_site(self, t, c));
        }
        for why in sites {
            self.with_b(|m| builtins::set_dyn_eval(m, why));
        }
        Some(kept)
    }

    fn apply_rule(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        // One worklist step can apply rules for a minute (`fill_instance`).
        // What is left out no longer matters: a stopped solve has no facts.
        if self.stopped() {
            return;
        }
        match *c {
            Cons::ClassBindingGet { dst } => self.read_class_binding(toks, dst),
            Cons::ClassBindingSet { src } => self.write_class_binding(toks, src),
            Cons::RestSpread { .. } => self.apply_rest_spread(n, c, toks),
            Cons::Identity { .. }
            | Cons::Detached
            | Cons::HasProp { .. }
            | Cons::ChainSet { .. }
            | Cons::ChainRecv { .. }
            | Cons::DefineOwn { .. }
            | Cons::FwdLoad { .. }
            | Cons::FwdStore { .. }
            | Cons::OwnProp { .. }
            | Cons::DeleteIdx { .. }
            | Cons::Meta { .. }
            | Cons::Load { .. }
            | Cons::ExportsLoad { .. }
            | Cons::ProtoKey { .. }
            | Cons::CjsPublish { .. }
            | Cons::LenIndex { .. }
            | Cons::RestLen { .. }
            | Cons::LenPermuted { .. }
            | Cons::CopyLen { .. }
            | Cons::IndexHole
            | Cons::IndexHoleIn { .. }
            | Cons::IndexKept
            | Cons::MapEntryAt { .. }
            | Cons::OwnValues { .. }
            | Cons::OwnKeys { .. }
            | Cons::OwnNames { .. }
            | Cons::OwnDescriptor { .. }
            | Cons::OwnDescs { .. }
            | Cons::Store { .. } => self.apply_loads(n, c, toks, prim),
            Cons::Call { .. }
            | Cons::CallThis { .. }
            | Cons::New { .. }
            | Cons::NewViewSpecies { .. }
            | Cons::NewProgram { .. }
            | Cons::FromArrayLike { .. }
            | Cons::ReflectNew { .. }
            | Cons::ReflectNewTarget { .. }
            | Cons::NewNamed { .. }
            | Cons::MCall { .. }
            | Cons::Chain { .. }
            | Cons::Raise { .. }
            | Cons::HandRaise { .. }
            | Cons::InterpRuns { .. }
            | Cons::TopSink { .. }
            | Cons::RuntimeStore { .. } => self.apply_invoke(n, c, toks, prim),
            Cons::GreaterThan { .. }
            | Cons::IntegerEqual { .. }
            | Cons::PrimEqual { .. }
            | Cons::PrimNoneOf { .. }
            | Cons::TypeofValue { .. }
            | Cons::SameObject { .. }
            | Cons::ProxyArmTarget { .. }
            | Cons::DeclaredArm { .. }
            | Cons::Guard { .. }
            | Cons::RecordEntry { .. }
            | Cons::SpreadOther { .. }
            | Cons::SpreadForeign { .. }
            | Cons::SpreadPosSrc { .. }
            | Cons::EventsPart { .. }
            | Cons::ArrayRecordEntry { .. }
            | Cons::Defined { .. }
            | Cons::NotNullish { .. }
            | Cons::NotUndefined { .. }
            | Cons::NotNull { .. }
            | Cons::TypeIs { .. }
            | Cons::StrEqual { .. }
            | Cons::ProtoObjects { .. }
            | Cons::NotBuffer { .. }
            | Cons::Brand { .. }
            | Cons::CallableValues { .. }
            | Cons::StackOverride { .. }
            | Cons::NotObjectProto { .. }
            | Cons::PlainProto { .. }
            | Cons::NotInstance { .. }
            | Cons::MemberOf { .. }
            | Cons::Meet { .. }
            | Cons::NotRegExp { .. } => self.apply_narrow(n, c, toks, prim),
            Cons::FieldTruthy { .. }
            | Cons::Objects { .. }
            | Cons::KeySplit { .. }
            | Cons::TypeofObject { .. }
            | Cons::Fulfil { .. }
            | Cons::IterSelf { .. }
            | Cons::Falsy { .. }
            | Cons::TopIfAny { .. }
            | Cons::RequireSpec { .. }
            | Cons::ImportSpec { .. }
            | Cons::TopIfTop { .. } => self.apply_truthy(n, c, toks, prim),
            Cons::DeleteKey { .. }
            | Cons::Hard { .. }
            | Cons::DefineKey { .. }
            | Cons::DefineAll { .. }
            | Cons::DefineDesc { .. }
            | Cons::AddsKeys
            | Cons::Implicit { .. }
            | Cons::BoundCall { .. }
            | Cons::HasInstance { .. }
            | Cons::UnnamedSet { .. }
            | Cons::JsonOwn { .. }
            | Cons::CreateProto { .. } => self.apply_define(n, c, toks, prim),
            Cons::ChainUnion { .. }
            | Cons::ProtoClosure { .. }
            | Cons::AnyAccessors { .. }
            | Cons::ProtoMethods { .. }
            | Cons::StoreTopProto { .. }
            | Cons::Super { .. }
            | Cons::SuperFrom { .. }
            | Cons::ReflectRecv { .. }
            | Cons::HolderStep { .. }
            | Cons::VisitHolders { .. }
            | Cons::VisitStop { .. } => self.apply_proto_chain(c, toks),
            Cons::SuperCtor { .. }
            | Cons::SuperCtorParent { .. }
            | Cons::BirthField { .. }
            | Cons::ThisFrom { .. } => self.apply_super_ctor(c, toks),
            Cons::Accessor { .. }
            | Cons::NoGetter { .. }
            | Cons::CaptureStack { .. }
            | Cons::AnnexBDefine { .. }
            | Cons::AnnexBLookup { .. }
            | Cons::AccessorInstall { .. } => self.apply_accessor(n, c, toks, prim),
            Cons::ProtoFrom { .. }
            | Cons::ProtoGiven { .. }
            | Cons::ParentGiven { .. }
            | Cons::ProtoOf { .. }
            | Cons::ProtoValues { .. }
            | Cons::PlainKey { .. } => self.apply_proto_given(c, toks, prim),
            Cons::IterNext { .. }
            | Cons::IdxLoad { .. }
            | Cons::EnumLoad { .. }
            | Cons::EnumChain { .. }
            | Cons::ForInAcc { .. }
            | Cons::DescriptorKey { .. }
            | Cons::ForInMeet { .. }
            | Cons::ElemUndef { .. }
            | Cons::IdxOwnLoad { .. }
            | Cons::IdxOwnKey { .. }
            | Cons::OwnGate { .. }
            | Cons::OwnTest { .. } => self.apply_enumerate(n, c, toks, prim),
            Cons::IdxKey { .. }
            | Cons::IdxMCall { .. }
            | Cons::IdxKeyCall { .. }
            | Cons::ForInBody { .. }
            | Cons::ForInKeys { .. } => self.apply_idx_key(n, c, toks, prim),
            Cons::DefineAnyKey { .. }
            | Cons::DefineKeyed { .. }
            | Cons::DeleteKeyed { .. }
            | Cons::MapKeyed { .. }
            | Cons::DeleteEnum { .. }
            | Cons::DeleteSym { .. }
            | Cons::DeleteEnumWhen { .. }
            | Cons::StoreKeyed { .. }
            | Cons::EnumKeyStore { .. }
            | Cons::EnumKeyAny { .. } => self.apply_keyed_store(n, c, toks, prim),
            Cons::StoreIndexed { .. } | Cons::AccessorKeyed { .. } => {
                self.apply_indexed(n, c, toks, prim)
            }
            Cons::Range { .. }
            | Cons::Arith { .. }
            | Cons::ConsoleFormat { .. }
            | Cons::ObjTagProbe { .. }
            | Cons::CaseMap { .. } => self.apply_ops(n, c, toks, prim),
            Cons::Plus { .. }
            | Cons::ArrayLenArg { .. }
            | Cons::ViewedBuffer { .. }
            | Cons::StrReplace { .. }
            | Cons::TextOp { .. }
            | Cons::StrSplit { .. }
            | Cons::StrIndex { .. }
            | Cons::StrSubstring { .. }
            | Cons::StrAt { .. }
            | Cons::ClassReplace { .. }
            | Cons::RegExpPattern { .. }
            | Cons::Captures { .. }
            | Cons::ShareBuffer { .. }
            | Cons::ConvBufferWatch { .. } => self.apply_strings(n, c, toks, prim),
            Cons::ThisTo { .. }
            | Cons::CallArgs { .. }
            | Cons::Spread { .. }
            | Cons::JsonCopy { .. }
            | Cons::SpreadFrom { .. }
            | Cons::OwnComputedKey { .. }
            | Cons::OwnProtoKey { .. }
            | Cons::NativeThis { .. } => self.apply_args(n, c, toks, prim),
            Cons::ThisInst { .. }
            | Cons::ProxyCallee { .. }
            | Cons::BuiltinCallee
            | Cons::NativeParent { .. }
            | Cons::NewTargetHard { .. } => self.apply_callees(n, c, toks, prim),
        }
    }
}
