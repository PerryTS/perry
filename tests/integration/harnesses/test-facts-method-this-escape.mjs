
// Standalone linked regression: no application sources or credentials.
// PERRY_BIN=/path/to/perry PERRY_RUNTIME_DIR=/matching/runtime node tests/integration/harnesses/test-facts-method-this-escape.mjs
import { verifyFacts } from './verify-facts.mjs';

// A method passes `this` to a callback in another module. The callback
// writes a string to `n`, so the owner cannot assume `n` stays numeric.
verifyFacts('facts_method_this_escape');
