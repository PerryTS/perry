// Module-level array literals of constants. A module that is not the entry is a
// compile-time evaluation candidate, so these are imaged into the binary: old
// from the start, never traced by a collector.
export const fillSlots: any[] = [0, 0, 0, 0, 0, 0, 0, 0];
export const reverseSlots: any[] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
