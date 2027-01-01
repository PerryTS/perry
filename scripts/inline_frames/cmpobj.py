#!/usr/bin/env python3
# cmpobj.py <dirA> <dirB> [label]: the unit objects two compiles of one program kept (PERRY_KEEP_UNIT_OBJECTS=<dir>),
# paired by file name (<module>.<n>.c.o = a unit with inline chains, .n.o = one without). ELF64 little-endian.
# Per pair: "bytes" = the two files are the same bytes; "equal" = the same apart from the inline-frame section, i.e.
#   every section except perry_inl, its relocation section, the symbol/string tables and group lists (their indexes
#   shift when a section is added): name, type, flags, alignment and bytes, in order;
#   every relocation of those sections as (section, offset, type, symbol name or section name, addend);
#   every symbol except the section symbol of perry_inl as (name, info, other, section name, value, size), sorted.
# Use: A = a normal compile, B = a second normal compile (the noise floor: every pair must be "bytes"), then
#      A = normal, B = PERRY_INLINE_FRAMES_STDPIPE=1 (units with chains through LLVM's entry without the handler).
import sys, struct, os
def load(path):
    d = open(path, 'rb').read()
    assert d[:6] == b'\x7fELF\x02\x01', path
    shoff, = struct.unpack_from('<Q', d, 0x28); shentsize, shnum, shstrndx = struct.unpack_from('<HHH', d, 0x3a)
    sh = [struct.unpack_from('<IIQQQQIIQQ', d, shoff + i * shentsize) for i in range(shnum)]
    def cstr(tab, off): return tab[off:tab.index(b'\0', off)].decode()
    strs = d[sh[shstrndx][4]:sh[shstrndx][4] + sh[shstrndx][5]]
    names = [cstr(strs, s[0]) for s in sh]
    data = [b'' if s[1] == 8 else d[s[4]:s[4] + s[5]] for s in sh]
    skip = set(i for i, n in enumerate(names) if n == 'perry_inl')
    def sec(i):   # a section's name and its number among the kept sections of that name
        if i == 0 or i >= len(names): return 'shndx:%d' % i
        return names[i] + '#' + str(sum(1 for k in range(i) if names[k] == names[i] and k not in skip))
    symtab = next((i for i, s in enumerate(sh) if s[1] == 2), None)
    syms, full = [], []
    if symtab is not None:
        st = data[sh[symtab][6]]
        for o in range(0, len(data[symtab]), 24):
            n, info, other, shndx, val, size = struct.unpack_from('<IBBHQQ', data[symtab], o)
            nm = cstr(st, n)
            if info & 15 == 3 and shndx < len(names): nm = 'section:' + sec(shndx)
            syms.append(nm)
            if not (info & 15 == 3 and shndx in skip): full.append((nm, info, other, sec(shndx), val, size))
    secs, rels, inl = [], [], 0
    for i, s in enumerate(sh):
        if i in skip: inl += s[5]; continue
        if s[1] in (2, 3, 17): continue          # symtab, strtab, group
        if s[1] == 4:                              # rela
            if s[7] in skip: continue
            for o in range(0, len(data[i]), 24):
                off, info, add = struct.unpack_from('<QQq', data[i], o)
                rels.append((sec(s[7]), off, info & 0xffffffff, syms[info >> 32], add))
            continue
        secs.append((names[i], s[1], s[2] & ~0x200, s[8], data[i]))   # flags without SHF_GROUP
    return secs, rels, sorted(full[1:]), inl, sum(len(x[4]) for x in secs if x[2] & 4)
A, B = sys.argv[1], sys.argv[2]; label = sys.argv[3] if len(sys.argv) > 3 else A + ' vs ' + B
fa, fb = set(f for f in os.listdir(A) if f.endswith('.o')), set(f for f in os.listdir(B) if f.endswith('.o'))
t = dict(c=0, n=0, c_bytes=0, n_bytes=0, c_equal=0, n_equal=0, text=0, inl_a=0, inl_b=0); bad = []
for f in sorted(fa & fb):
    k = 'c' if f.endswith('.c.o') else 'n'; t[k] += 1
    if open(os.path.join(A, f), 'rb').read() == open(os.path.join(B, f), 'rb').read(): t[k + '_bytes'] += 1
    sa, ra, ya, ia, ta = load(os.path.join(A, f)); sb, rb, yb, ib, _ = load(os.path.join(B, f))
    t['inl_a'] += ia; t['inl_b'] += ib
    if k == 'c': t['text'] += ta
    if sa == sb and ra == rb and ya == yb: t[k + '_equal'] += 1
    else:
        why = []
        if len(sa) != len(sb): why.append('section count %d/%d' % (len(sa), len(sb)))
        why += ['section %s (%d/%d bytes)' % (x[0], len(x[4]), len(y[4])) for x, y in zip(sa, sb) if x != y][:2]
        if ra != rb: why.append('relocations %d/%d' % (len(ra), len(rb)))
        if ya != yb: why.append('symbols %d/%d first %s' % (len(ya), len(yb), sorted(set(ya) ^ set(yb))[:1]))
        bad.append('%s: %s' % (f, ', '.join(why)))
print('%s: units=%d only_in_A=%d only_in_B=%d | with chains: %d, same bytes %d, equal apart from perry_inl %d (code bytes compared %d) | without chains: %d, same bytes %d, equal %d | perry_inl bytes A=%d B=%d | differing=%d'
      % (label, len(fa & fb), len(fa - fb), len(fb - fa), t['c'], t['c_bytes'], t['c_equal'], t['text'], t['n'], t['n_bytes'], t['n_equal'], t['inl_a'], t['inl_b'], len(bad)))
for b in bad[:12]: print('  DIFF', b)
