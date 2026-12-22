- **`--emit-types <DIR>` (experimental).** Writes each module's source into
  `DIR` with the types Perry proved for its locals (`number`, `string`,
  `number[]`) inserted as TypeScript annotations, read from the same entries
  `--opt-report` records. Unproven or conditionally proven bindings stay as
  written.
