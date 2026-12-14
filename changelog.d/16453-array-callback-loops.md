- **`every`, `some` and `forEach` with an inline arrow.** On an Array these
  calls now run as a loop at the call site that calls the arrow's body
  directly, whatever the arrow captures. Before, only `some` with an arrow
  that captures nothing did. A small `every` whose arrow captures an argument
  takes less than half the instructions, and vscode-textmate's tokenizer
  retires 1% to 12% fewer. The loop also sees an accessor the callback defines
  on a later index, and an index inherited from a prototype the callback sets.
