A local that a class captures and that is written after the capture (a
hoisted `var` assigned later, a counter a member increments) is now passed by
value when a member hands it to `new`: `new Parser(TEXT)` in such a member
constructed `Parser` with a one-element array holding `TEXT`. Bundled
Are-We-Fast-Yet DeltaBlue and Json ran into this (`key.customHash is not a
function`, `this.input.substring is not a function`).
