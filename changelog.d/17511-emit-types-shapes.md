- **`--emit-types` annotates shape-proven objects.** A `Ptr<Shape>` local gets
  its class name (a non-generic class declared once in the same module) or the
  object type of its record literal, with `number` for fields proven numeric.
  The return-type scanner also gives up on JSX in a default parameter instead
  of placing the annotation inside the JSX text.
