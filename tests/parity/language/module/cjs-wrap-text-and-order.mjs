// The CommonJS wrap reads statements, not text: a comment or a template that
// holds one changes nothing. And a class in a module moves no evaluation: a
// `require` and a static field run where they stand.
import * as text from './fixtures/cjs_wrap_text/text.cjs';
import order from './fixtures/cjs_wrap_text/order.cjs';
import defaultClass from './fixtures/cjs_wrap_text/default_class.cjs';
import named from './fixtures/cjs_wrap_text/default_class_name.cjs';

console.log(Object.keys(text).filter((key) => key !== 'module.exports').join());
console.log(Object.keys(text.default).join(), JSON.stringify(text.make()));
console.log(JSON.stringify(order.make()));
console.log(JSON.stringify(defaultClass.make()), JSON.stringify(defaultClass.name));
console.log(JSON.stringify(named.make()), named.other());
