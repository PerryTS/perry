//! Which rules make a String or a Number no operand holds (R-KEY-PROGTEXT).

use super::Cons;

impl Cons {
    /// Rule R-KEY-PROGTEXT: may the rule make a String its operands do not
    /// hold, or a Number whose digits name a key (ECMA-262 7.1.19, 7.1.17:
    /// ToPropertyKey of a Number is its decimal text, which a key
    /// enumeration gives back as a String)? A run of a body with such a rule
    /// copies the rule, so a run per text the rule made would open the next
    /// (`Model::runs_end`). Decided by what the kind computes, not by where
    /// its result goes: a sum used as a key only (`Cons::Plus::key`) still
    /// leaves the body, as a property name or as a Proxy trap's argument.
    ///
    /// No wildcard: a new kind has to be put on one side.
    pub(crate) fn makes_text(&self) -> bool {
        match self {
            // The text is computed from the operands' texts.
            Cons::Plus { .. }
            | Cons::CaseMap { .. }
            | Cons::TextOp { .. }
            | Cons::StrReplace { .. }
            | Cons::StrSplit { .. }
            | Cons::ClassReplace { .. }
            | Cons::StrSubstring { .. }
            | Cons::StrAt { .. }
            | Cons::Captures { .. }
            | Cons::ObjTagProbe { .. } => true,
            // A Number is computed.
            Cons::Range { .. } | Cons::StrIndex { .. } => true,
            // Every other kind hands on values and names that exist (copies,
            // reads, stores, tests, enumerated keys), runs a function (whose
            // own body answers for itself), or gives a value of an unknown
            // text or Number, which has no text of its own.
            Cons::DeclaredArm { .. }
            | Cons::SameObject { .. }
            | Cons::IntegerEqual { .. }
            | Cons::PrimEqual { .. }
            | Cons::StrEqual { .. }
            | Cons::PrimNoneOf { .. }
            | Cons::TypeofValue { .. }
            | Cons::GreaterThan { .. }
            | Cons::ProxyArmTarget { .. }
            | Cons::Identity { .. }
            | Cons::PlainProto { .. }
            | Cons::Detached { .. }
            | Cons::ProtoKey { .. }
            | Cons::Load { .. }
            | Cons::ExportsLoad { .. }
            | Cons::JsonOwn { .. }
            | Cons::OwnValues { .. }
            | Cons::MapEntryAt { .. }
            | Cons::MapKeyed { .. }
            | Cons::KeySplit { .. }
            | Cons::OwnKeys { .. }
            | Cons::OwnNames { .. }
            | Cons::DescriptorKey { .. }
            | Cons::OwnDescriptor { .. }
            | Cons::OwnDescs { .. }
            | Cons::IndexHole
            | Cons::IndexHoleIn { .. }
            | Cons::IndexKept
            | Cons::CjsPublish { .. }
            | Cons::ClassBindingGet { .. }
            | Cons::ClassBindingSet { .. }
            | Cons::Store { .. }
            | Cons::Call { .. }
            | Cons::CallThis { .. }
            | Cons::New { .. }
            | Cons::NewViewSpecies { .. }
            | Cons::NewProgram { .. }
            | Cons::ReflectNew { .. }
            | Cons::ReflectNewTarget { .. }
            | Cons::NewNamed { .. }
            | Cons::MCall { .. }
            | Cons::Chain { .. }
            | Cons::TopSink { .. }
            | Cons::InterpRuns { .. }
            | Cons::Raise { .. }
            | Cons::HandRaise { .. }
            | Cons::RuntimeStore { .. }
            | Cons::TopIfAny { .. }
            | Cons::RequireSpec { .. }
            | Cons::ImportSpec { .. }
            | Cons::TopIfTop { .. }
            | Cons::Guard { .. }
            | Cons::Defined { .. }
            | Cons::NotNullish { .. }
            | Cons::FieldTruthy { .. }
            | Cons::Fulfil { .. }
            | Cons::IterSelf { .. }
            | Cons::Falsy { .. }
            | Cons::NotUndefined { .. }
            | Cons::NotNull { .. }
            | Cons::RecordEntry { .. }
            | Cons::ArrayRecordEntry { .. }
            | Cons::SpreadOther { .. }
            | Cons::SpreadPosSrc { .. }
            | Cons::EventsPart { .. }
            | Cons::SpreadForeign { .. }
            | Cons::RestSpread { .. }
            | Cons::TypeIs { .. }
            | Cons::NotBuffer { .. }
            | Cons::NotObjectProto { .. }
            | Cons::CallableValues { .. }
            | Cons::StackOverride { .. }
            | Cons::NotInstance { .. }
            | Cons::MemberOf { .. }
            | Cons::Meet { .. }
            | Cons::NotRegExp { .. }
            | Cons::ProtoObjects { .. }
            | Cons::Objects { .. }
            | Cons::TypeofObject { .. }
            | Cons::Brand { .. }
            | Cons::Hard { .. }
            | Cons::DeleteKey { .. }
            | Cons::HasProp { .. }
            | Cons::OwnProp { .. }
            | Cons::DeleteIdx { .. }
            | Cons::Meta { .. }
            | Cons::DefineKey { .. }
            | Cons::NoGetter { .. }
            | Cons::DefineAll { .. }
            | Cons::DefineDesc { .. }
            | Cons::AddsKeys
            | Cons::Implicit { .. }
            | Cons::HasInstance { .. }
            | Cons::BoundCall { .. }
            | Cons::CreateProto { .. }
            | Cons::ChainUnion { .. }
            | Cons::ProtoGiven { .. }
            | Cons::ParentGiven { .. }
            | Cons::ProtoClosure { .. }
            | Cons::ProtoMethods { .. }
            | Cons::AnyAccessors { .. }
            | Cons::UnnamedSet { .. }
            | Cons::StoreTopProto { .. }
            | Cons::ChainSet { .. }
            | Cons::ChainRecv { .. }
            | Cons::FwdLoad { .. }
            | Cons::FwdStore { .. }
            | Cons::DefineOwn { .. }
            | Cons::Super { .. }
            | Cons::SuperFrom { .. }
            | Cons::ReflectRecv { .. }
            | Cons::SuperCtor { .. }
            | Cons::SuperCtorParent { .. }
            | Cons::ThisFrom { .. }
            | Cons::BirthField { .. }
            | Cons::Accessor { .. }
            | Cons::AccessorInstall { .. }
            | Cons::AnnexBDefine { .. }
            | Cons::CaptureStack { .. }
            | Cons::AnnexBLookup { .. }
            | Cons::ProtoFrom { .. }
            | Cons::ProtoOf { .. }
            | Cons::ProtoValues { .. }
            | Cons::PlainKey { .. }
            | Cons::IterNext { .. }
            | Cons::FromArrayLike { .. }
            | Cons::NewTargetHard { .. }
            | Cons::NativeParent { .. }
            | Cons::IdxLoad { .. }
            | Cons::IdxKey { .. }
            | Cons::ElemUndef { .. }
            | Cons::IdxOwnLoad { .. }
            | Cons::IdxOwnKey { .. }
            | Cons::OwnTest { .. }
            | Cons::OwnGate { .. }
            | Cons::EnumChain { .. }
            | Cons::EnumLoad { .. }
            | Cons::ForInAcc { .. }
            | Cons::ForInMeet { .. }
            | Cons::IdxMCall { .. }
            | Cons::IdxKeyCall { .. }
            | Cons::ForInBody { .. }
            | Cons::ForInKeys { .. }
            | Cons::DefineKeyed { .. }
            | Cons::DeleteKeyed { .. }
            | Cons::DeleteEnum { .. }
            | Cons::DeleteSym { .. }
            | Cons::DeleteEnumWhen { .. }
            | Cons::DefineAnyKey { .. }
            | Cons::StoreKeyed { .. }
            | Cons::EnumKeyStore { .. }
            | Cons::EnumKeyAny { .. }
            | Cons::StoreIndexed { .. }
            | Cons::AccessorKeyed { .. }
            | Cons::Arith { .. }
            | Cons::LenIndex { .. }
            | Cons::RestLen { .. }
            | Cons::LenPermuted { .. }
            | Cons::CopyLen { .. }
            | Cons::ConsoleFormat { .. }
            | Cons::RegExpPattern { .. }
            | Cons::ArrayLenArg { .. }
            | Cons::ShareBuffer { .. }
            | Cons::ConvBufferWatch { .. }
            | Cons::ViewedBuffer { .. }
            | Cons::ThisTo { .. }
            | Cons::CallArgs { .. }
            | Cons::Spread { .. }
            | Cons::JsonCopy { .. }
            | Cons::SpreadFrom { .. }
            | Cons::OwnComputedKey { .. }
            | Cons::OwnProtoKey { .. }
            | Cons::ThisInst { .. }
            | Cons::NativeThis { .. }
            | Cons::BuiltinCallee
            | Cons::ProxyCallee { .. }
            | Cons::HolderStep { .. }
            | Cons::VisitHolders { .. }
            | Cons::VisitStop { .. } => false,
        }
    }
}
