/* The manifest function reaches the runtime only through another object. */
extern double natind_helper(double o);
double js_natind_get(double o) { return natind_helper(o); }
