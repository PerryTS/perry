- **Typed getters and setters on classes that assign fields in the constructor.**
  When the constructor ran other code between its field stores (common under a
  tsconfig `target` before ES2022), a typed accessor site such as
  `g.themeProvider` could never pass its receiver guard and took the generic
  by-name read every time. The site now calls the compiled accessor directly;
  a loop over such a getter runs about 55x fewer instructions.
