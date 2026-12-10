- **Lint gates follow the direct pushes on main.** Concat spread and array
  searches pass their rooted arrays through scoped pointers, and the shape
  carrier notes live in `object/shapes_carrier_notes.rs`. No behavior change.
