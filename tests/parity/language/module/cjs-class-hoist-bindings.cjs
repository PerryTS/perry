// A class moves out of the CommonJS factory only when it reads no binding of
// the factory, in whatever way the source declares it. `globalThis` as a value
// keeps the program open, so each module below is wrapped in a factory.
const open = globalThis;
open.hoistOpen = 1;
try {
  console.log('same_line', JSON.stringify(require('./fixtures/cjs_class_hoist/same_line.cjs').make()));
} catch (e) {
  console.log('same_line', String(e));
}
try {
  console.log('declarators', JSON.stringify(require('./fixtures/cjs_class_hoist/declarators.cjs').make()));
} catch (e) {
  console.log('declarators', String(e));
}
try {
  console.log('patterns', JSON.stringify(require('./fixtures/cjs_class_hoist/patterns.cjs').make()));
} catch (e) {
  console.log('patterns', String(e));
}
try {
  console.log('after_brace', JSON.stringify(require('./fixtures/cjs_class_hoist/after_brace.cjs').make()));
} catch (e) {
  console.log('after_brace', String(e));
}
try {
  console.log('keyword_newline', JSON.stringify(require('./fixtures/cjs_class_hoist/keyword_newline.cjs').make()));
} catch (e) {
  console.log('keyword_newline', String(e));
}
try {
  console.log('after_regex', JSON.stringify(require('./fixtures/cjs_class_hoist/after_regex.cjs').make()));
} catch (e) {
  console.log('after_regex', String(e));
}
try {
  console.log('functions', JSON.stringify(require('./fixtures/cjs_class_hoist/functions.cjs').make()));
} catch (e) {
  console.log('functions', String(e));
}
try {
  console.log('function_twice', JSON.stringify(require('./fixtures/cjs_class_hoist/function_twice.cjs').make()));
} catch (e) {
  console.log('function_twice', String(e));
}
try {
  console.log('classes', JSON.stringify(require('./fixtures/cjs_class_hoist/classes.cjs').make()));
} catch (e) {
  console.log('classes', String(e));
}
try {
  console.log('parent', JSON.stringify(require('./fixtures/cjs_class_hoist/parent.cjs').make()));
} catch (e) {
  console.log('parent', String(e));
}
try {
  console.log('block_vars', JSON.stringify(require('./fixtures/cjs_class_hoist/block_vars.cjs').make()));
} catch (e) {
  console.log('block_vars', String(e));
}
try {
  console.log('spread', JSON.stringify(require('./fixtures/cjs_class_hoist/spread.cjs').make()));
} catch (e) {
  console.log('spread', String(e));
}
try {
  console.log('template_class', JSON.stringify(require('./fixtures/cjs_class_hoist/template_class.cjs').make()));
} catch (e) {
  console.log('template_class', String(e));
}
try {
  console.log('template_nested', JSON.stringify(require('./fixtures/cjs_class_hoist/template_nested.cjs').make()));
} catch (e) {
  console.log('template_nested', String(e));
}
try {
  console.log('nested_class', JSON.stringify(require('./fixtures/cjs_class_hoist/nested_class.cjs').make()));
} catch (e) {
  console.log('nested_class', String(e));
}
try {
  console.log('comments', JSON.stringify(require('./fixtures/cjs_class_hoist/comments.cjs').make()));
} catch (e) {
  console.log('comments', String(e));
}
try {
  console.log('asi', JSON.stringify(require('./fixtures/cjs_class_hoist/asi.cjs').make()));
} catch (e) {
  console.log('asi', String(e));
}
