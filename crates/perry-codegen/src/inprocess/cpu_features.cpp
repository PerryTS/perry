// LLVM's C API does not say what the processor of a target machine has.
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/Target/TargetMachine.h"

// Whether the processor has every feature named, such as "+crc".
extern "C" bool perry_llvm_has_features(void *machine, const char *features) {
    auto *target = static_cast<llvm::TargetMachine *>(machine);
    return target->getMCSubtargetInfo().checkFeatures(features);
}
