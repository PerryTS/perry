/* A reference to a lookup entry from a unit nothing refers to: a local
   symbol in a section of its own. A link drops it, so the library reaches
   no such entry. */
#ifdef __APPLE__
__asm__(".section __DATA,__natdead\n.p2align 3\n_natdead_unused:\n.quad _js_object_get_field_by_name\n.text\n");
#else
__asm__(".pushsection .data.natdead_unused,\"aw\"\n.p2align 3\nnatdead_unused:\n.quad js_object_get_field_by_name\n.popsection\n");
#endif
/* A C math name: on glibc Linux the runtime archives define it, over
   constants only, so the library still reaches no program state. */
double acos(double);
static volatile double natdead_one = 1.0;
double js_natdead_same(double v) { return v + acos(natdead_one); }
