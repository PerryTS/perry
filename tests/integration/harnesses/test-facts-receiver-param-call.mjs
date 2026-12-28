
// Standalone linked regression: no application sources or credentials.
// PERRY_BIN=/path/to/perry PERRY_RUNTIME_DIR=/matching/runtime node tests/integration/harnesses/test-facts-receiver-param-call.mjs
import { verifyFacts } from './verify-facts.mjs';

// A parameter becomes a method on an object passed across modules.
// Calling it with that receiver can change `this.n` from a number to a string.
verifyFacts('facts_receiver_param_call');
