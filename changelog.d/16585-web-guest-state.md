The WASIP1 runtime keeps reactive UI values and callbacks in the guest so moving garbage collection can update them. Browser hosts receive opaque callback IDs instead of raw closure addresses.
