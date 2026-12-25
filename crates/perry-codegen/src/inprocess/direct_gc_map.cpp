// Debug mode: emit a unit as an object with Perry's compact GC map in it,
// without printing the unit as assembly and assembling it again.
//
// LLVM asks the GCMetadataPrinter of a function's GC strategy to write the
// stack maps (`AsmPrinter::emitStackMaps`) and writes `.llvm_stackmaps` only
// if the printer declines. `perry-statepoint` is `statepoint-example` with
// that printer. The printer lets LLVM serialize its map into a text buffer,
// hands the text to the same rewrite the assembly path runs, and assembles
// the compact map the rewrite returns onto the object being written. The
// unit's code never becomes text.
//
// Not built for Windows hosts: they link LLVM-C.dll, which exports the C API
// only.
#include "llvm-c/Core.h"
#include "llvm/ADT/SmallString.h"
#include "llvm/CodeGen/AsmPrinter.h"
#include "llvm/CodeGen/GCMetadataPrinter.h"
#include "llvm/CodeGen/MachineModuleInfo.h"
#include "llvm/CodeGen/StackMaps.h"
#include "llvm/IR/DerivedTypes.h"
#include "llvm/IR/GCStrategy.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/Module.h"
#include "llvm/MC/MCAsmBackend.h"
#include "llvm/MC/MCAsmInfo.h"
#include "llvm/MC/MCCodeEmitter.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCInstPrinter.h"
#include "llvm/MC/MCParser/MCAsmParser.h"
#include "llvm/MC/MCParser/MCTargetAsmParser.h"
#include "llvm/MC/MCStreamer.h"
#include "llvm/MC/MCSymbol.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/FormattedStream.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/SourceMgr.h"
#include "llvm/Target/TargetMachine.h"

#include <cstring>
#include <string>
#include <vector>

using namespace llvm;

extern "C" {
// Appends bytes to the string behind `sink`.
typedef void (*perry_gc_map_put)(void *sink, const char *bytes, size_t len);
// The rewrite: `text` is one `name:` line per defined function, then LLVM's
// stack-map block. Puts the compact-map text, or the reason it failed (then
// returns false).
typedef bool (*perry_gc_map_rewrite)(void *user, const char *text, size_t len,
                                     void *sink, perry_gc_map_put put);
}

namespace {

const char StrategyName[] = "perry-statepoint";
const char LlvmStrategyName[] = "statepoint-example";
// A line of the rewrite's answer that names a function's entry:
// `#perry_bind\t<label>\t<definition line>`.
const char BindLine[] = "#perry_bind\t";

struct Emission {
  perry_gc_map_rewrite Rewrite;
  void *User;
  std::string Error;
};

// The emission running on this thread. The printer is created by LLVM's
// registry, which passes it nothing.
thread_local Emission *Current = nullptr;

void put(void *sink, const char *bytes, size_t len) {
  static_cast<std::string *>(sink)->append(bytes, len);
}

void collectDiagnostic(const SMDiagnostic &diagnostic, void *context) {
  auto *error = static_cast<std::string *>(context);
  if (diagnostic.getKind() != SourceMgr::DK_Error)
    return;
  if (!error->empty())
    error->push_back('\n');
  error->append(diagnostic.getMessage().str());
  error->append(" in: ");
  error->append(diagnostic.getLineContents().str());
}

// LLVM's block names the label after each call (`.Ltmp9-fn`). A temporary
// label of the object pipeline is not entered under its name, so the name in
// the text would be a second, undefined symbol: that symbol gets the label's
// own position.
void bindByName(const MCExpr *expression, MCContext &context) {
  if (const auto *binary = dyn_cast<MCBinaryExpr>(expression)) {
    bindByName(binary->getLHS(), context);
    bindByName(binary->getRHS(), context);
    return;
  }
  const auto *reference = dyn_cast<MCSymbolRefExpr>(expression);
  if (!reference)
    return;
  const MCSymbol &label = reference->getSymbol();
  if (!label.isTemporary() || !label.isInSection() || label.getName().empty())
    return;
  MCSymbol *named = context.getOrCreateSymbol(label.getName());
  if (named == &label || !named->isUndefined())
    return;
  named->setFragment(label.getFragment());
  named->setOffset(label.getOffset());
}

// The fields of LLVM's StatepointGC (BuiltinGCs.cpp), and UsesMetadata:
// without it the AsmPrinter never looks for a printer.
class PerryStatepointGC : public GCStrategy {
public:
  PerryStatepointGC() {
    UseStatepoints = true;
    UseRS4GC = true;
    NeededSafePoints = false;
    UsesMetadata = true;
  }

  std::optional<bool> isGCManagedPointer(const Type *Ty) const override {
    return cast<PointerType>(Ty)->getAddressSpace() == 1;
  }
};

class PerryMapPrinter : public GCMetadataPrinter {
public:
  bool emitStackMaps(StackMaps &SM, AsmPrinter &AP) override {
    Emission *emission = Current;
    if (!emission)
      report_fatal_error("perry-statepoint code emitted outside Perry's object emission");
    if (SM.getCSInfos().empty())
      return true;
    if (!emission->Error.empty())
      return true;

    MCContext &context = AP.OutContext;
    const TargetMachine &machine = AP.TM;
    const Target &target = machine.getTarget();
    const MCAsmInfo &info = machine.getMCAsmInfo();

    // One `name:` line per defined function: the definitions the rewrite
    // looks up, by line.
    std::string text;
    std::vector<MCSymbol *> definitions;
    {
      raw_string_ostream out(text);
      for (const Function &function : *AP.MMI->getModule()) {
        if (function.isDeclaration())
          continue;
        MCSymbol *symbol = machine.getSymbol(&function);
        symbol->print(out, &info);
        out << ":\n";
        definitions.push_back(symbol);
      }
    }

    // Before the serialization, which empties the list.
    for (const auto &site : SM.getCSInfos())
      bindByName(site.CSOffsetExpr, context);

    // LLVM's own serialization, into text and not into the object.
    {
      SmallString<0> block;
      {
        raw_svector_ostream blockStream(block);
        std::unique_ptr<MCInstPrinter> instructions(target.createMCInstPrinter(
            machine.getTargetTriple(), info.getAssemblerDialect(), info,
            *machine.getMCInstrInfo(), machine.getMCRegisterInfo()));
        std::unique_ptr<MCStreamer> printer(createAsmStreamer(
            context, std::make_unique<formatted_raw_ostream>(blockStream),
            std::move(instructions), nullptr, nullptr));
        std::swap(AP.OutStreamer, printer);
        SM.serializeToStackMapSection();
        std::swap(AP.OutStreamer, printer);
      }
      text.append(block.data(), block.size());
    }

    std::string answer;
    if (!emission->Rewrite(emission->User, text.data(), text.size(), &answer, put)) {
      emission->Error = answer.empty() ? "the compact-map rewrite failed" : answer;
      return true;
    }

    // Entry labels first: each is the function's own position, as a label
    // written directly after the function's would be.
    std::string compact;
    StringRef rest(answer);
    while (!rest.empty()) {
      StringRef line;
      std::tie(line, rest) = rest.split('\n');
      if (!line.consume_front(BindLine)) {
        compact.append(line.data(), line.size());
        compact.push_back('\n');
        continue;
      }
      StringRef label, index;
      std::tie(label, index) = line.split('\t');
      size_t at = 0;
      if (index.getAsInteger(10, at) || at >= definitions.size()) {
        emission->Error = ("malformed entry binding for " + label).str();
        return true;
      }
      MCSymbol *function = definitions[at];
      if (!function->isInSection()) {
        emission->Error = ("the stack map names " + function->getName() +
                           ", which this object does not define")
                              .str();
        return true;
      }
      MCSymbol *entry = context.getOrCreateSymbol(label);
      if (!entry->isUndefined()) {
        emission->Error = ("entry label " + label + " is already defined").str();
        return true;
      }
      entry->setFragment(function->getFragment());
      entry->setOffset(function->getOffset());
    }

    // The map's text lives in the context's own source manager, as inline
    // assembly does: a fixup of it that fails at layout, after this printer
    // has returned, is reported against a location in it.
    context.initInlineSourceManager();
    SourceMgr &sources = *context.getInlineSourceManager();
    context.setDiagnosticHandler([emission](const SMDiagnostic &diagnostic, bool,
                                            const SourceMgr &, std::vector<const MDNode *> &) {
      collectDiagnostic(diagnostic, &emission->Error);
    });
    unsigned buffer = sources.AddNewSourceBuffer(
        MemoryBuffer::getMemBufferCopy(compact, "<perry gc map>"), SMLoc());
    std::unique_ptr<MCAsmParser> parser(
        createMCAsmParser(sources, context, *AP.OutStreamer, info, buffer));
    std::unique_ptr<MCTargetAsmParser> targetParser(target.createMCAsmParser(
        machine.getMCSubtargetInfo(), *parser, *machine.getMCInstrInfo()));
    if (!targetParser) {
      emission->Error = "this LLVM has no assembly parser for the target";
      return true;
    }
    parser->setTargetParser(*targetParser);
    if (parser->Run(/*NoInitialTextSection=*/true, /*NoFinalize=*/true) &&
        emission->Error.empty())
      emission->Error = "the compact GC map did not assemble";
    return true;
  }
};

GCRegistry::Add<PerryStatepointGC> RegisterStrategy(StrategyName,
                                                    "Perry statepoints with the compact map");
GCMetadataPrinterRegistry::Add<PerryMapPrinter> RegisterPrinter(StrategyName,
                                                               "Perry compact GC map");

char *message(const std::string &text) { return strdup(text.c_str()); }

} // namespace

// `LLVMTargetMachineEmitToMemoryBuffer(.., LLVMObjectFile, ..)` with the
// compact GC map written by `rewrite`. Returns true on failure, with
// `*error` set (free with `LLVMDisposeMessage`).
extern "C" bool perry_llvm_emit_object_with_gc_map(void *machineRef, LLVMModuleRef moduleRef,
                                                   perry_gc_map_rewrite rewrite, void *user,
                                                   LLVMMemoryBufferRef *object, char **error) {
  auto *machine = static_cast<TargetMachine *>(machineRef);
  Module *module = unwrap(moduleRef);

  // Every function LLVM would write a stack map for must go to the printer:
  // one left on another strategy would get `.llvm_stackmaps`, which the
  // runtime does not read.
  std::vector<Function *> renamed;
  for (Function &function : *module) {
    if (!function.hasGC())
      continue;
    if (function.getGC() != LlvmStrategyName) {
      for (Function *done : renamed)
        done->setGC(LlvmStrategyName);
      *error = message("function " + function.getName().str() + " has gc " + function.getGC() +
                       ": only " + LlvmStrategyName + " has a compact map");
      return true;
    }
    function.setGC(StrategyName);
    renamed.push_back(&function);
  }
  // The assembly rewrite drops this line with LLVM's block: the symbol it
  // names is the block's.
  SmallVector<Module::GlobalAsmFragment, 0> moduleAsm(module->getModuleInlineAsm().begin(),
                                                      module->getModuleInlineAsm().end());
  for (Module::GlobalAsmFragment &fragment : module->getModuleInlineAsm()) {
    std::string kept;
    StringRef rest(fragment.Asm);
    while (!rest.empty()) {
      StringRef line;
      std::tie(line, rest) = rest.split('\n');
      if (line.contains(".no_dead_strip") && line.contains("__LLVM_StackMaps"))
        continue;
      kept.append(line.data(), line.size());
      kept.push_back('\n');
    }
    fragment.Asm = std::move(kept);
  }
  auto restore = [&]() {
    for (Function *function : renamed)
      function->setGC(LlvmStrategyName);
    module->setModuleInlineAsm(ArrayRef<Module::GlobalAsmFragment>(moduleAsm));
  };

  module->setDataLayout(machine->createDataLayout());
  SmallString<0> bytes;
  raw_svector_ostream stream(bytes);
  Emission emission{rewrite, user, {}};
  {
    legacy::PassManager passes;
    auto *machineModule = new MachineModuleInfoWrapperPass(machine);
    if (machine->addPassesToEmitFile(passes, stream, nullptr, CodeGenFileType::ObjectFile,
                                     /*DisableVerify=*/true, machineModule)) {
      restore();
      *error = message("TargetMachine can't emit a file of this type");
      return true;
    }
    // The object pipeline leaves temporary labels unnamed; LLVM's stack-map
    // text names the label after each call.
    machineModule->getMMI().getContext().setUseNamesOnTempLabels(true);
    Current = &emission;
    passes.run(*module);
    Current = nullptr;
  }
  restore();
  if (!emission.Error.empty()) {
    *error = message(emission.Error);
    return true;
  }
  *object = LLVMCreateMemoryBufferWithMemoryRangeCopy(bytes.data(), bytes.size(), "");
  return false;
}
