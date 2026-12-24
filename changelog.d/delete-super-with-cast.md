`delete (super.m as any)` throws a ReferenceError, as `delete super.m` does. Before, the type assertion hid the `super` property.
