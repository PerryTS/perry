**`--debug` builds write ELF objects directly.** On ELF targets a debug build used to print every unit as assembly, rewrite
its GC stack map and assemble it again. LLVM now writes the object and the compact map in one step; the generated code is
unchanged. `PERRY_DEBUG_ASM_MAP=1` keeps the assembly path.
