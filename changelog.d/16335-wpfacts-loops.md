- **A namespace or host member patched by `eval` code is honoured.** While
  interpreted code can run, a call of `console.log`, `JSON.stringify` or a
  similar global member keeps its generic path, so `console.log = f` made by
  that code takes effect.
- **wpfacts loops that never converged now end.** The realm `__proto__`
  accessor models and the native-given settle pass no longer mint a call and a
  store per round, and the intrinsics handed to unknown code are capped so the
  rest stay precise.
