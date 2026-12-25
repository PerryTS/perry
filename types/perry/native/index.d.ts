// Type declarations for `perry/native` — explicit native layouts and owned
// arena storage. These public names map to Perry's existing verifier-backed
// native representation pipeline; the legacy ambient `Perry*` names remain
// available for compatibility.

/** Exact-width unsigned 8-bit integer when used in a native/POD contract. */
export type u8 = number & { readonly __perryU8?: never };

/** Convert a non-negative finite integer to `u8`, throwing when out of range. */
export declare function u8(value: number): u8;

/** Byte-sized native value; an alias for `u8`. */
export type byte = u8;

/** Exact-width signed 8-bit integer when used in a native/POD contract. */
export type i8 = number & { readonly __perryI8?: never };

/** Convert a finite integer to `i8`, throwing when it is out of range. */
export declare function i8(value: number): i8;

/** Exact-width signed 16-bit integer when used in a native/POD contract. */
export type i16 = number & { readonly __perryI16?: never };

/** Convert a finite integer to `i16`, throwing when it is out of range. */
export declare function i16(value: number): i16;

/** Exact-width signed 32-bit integer when used in a native/POD contract. */
export type i32 = number & { readonly __perryI32?: never };

/** Convert a finite integer to `i32`, throwing when it is out of range. */
export declare function i32(value: number): i32;

/** A `bigint` that fits in a signed 64-bit integer. */
export type i64 = bigint;

/** Convert a safe integer or a `bigint` to `i64`, throwing when it does not fit. */
export declare function i64(value: number | bigint): i64;

/** Exact-width unsigned 16-bit integer when used in a native/POD contract. */
export type u16 = number & { readonly __perryU16?: never };

/** Convert a non-negative finite integer to `u16`, throwing when out of range. */
export declare function u16(value: number): u16;

/** Exact-width unsigned 32-bit integer when used in a native/POD contract. */
export type u32 = number & { readonly __perryU32?: never };

/** Convert a non-negative finite integer to `u32`, throwing when out of range. */
export declare function u32(value: number): u32;

/** A `bigint` that fits in an unsigned 64-bit integer. */
export type u64 = bigint;

/** Convert a safe integer or a `bigint` to `u64`, throwing when it does not fit. */
export declare function u64(value: number | bigint): u64;

/** Target pointer-sized unsigned integer in a native/POD contract. */
export type usize = number & { readonly __perryUSize?: never };

/** Convert a non-negative safe integer to `usize`. */
export declare function usize(value: number): usize;

/** Target pointer-sized signed integer in a native/POD contract. */
export type isize = number & { readonly __perryISize?: never };

/** Convert a safe integer to `isize`. */
export declare function isize(value: number): isize;

/** IEEE-754 binary32 value when used in a native/POD contract. */
export type f32 = number & { readonly __perryF32?: never };

/** Round a finite number to its IEEE-754 binary32 representation. */
export declare function f32(value: number): f32;

/** IEEE-754 binary64 value when used in a native/POD contract. */
export type f64 = number & { readonly __perryF64?: never };

/** Validate a finite JavaScript number as an IEEE-754 binary64 value. */
export declare function f64(value: number): f64;

/**
 * A record with compiler-verified C field order, alignment, and padding.
 * Accepted fields are native scalar aliases, nested `pod` records, and the
 * compatible legacy `Perry*` scalar markers.
 *
 * @deprecated Write a class in a file that starts with `"use native"` and use
 * `alloc` and `free` of `@perryts/native`.
 */
export type pod<T> = T & { readonly __perryPod?: never };

/**
 * A read-only indexed view of POD records stored in a `NativeArena`.
 *
 * @deprecated Use `alloc(Class, n)` of `@perryts/native` in a native file.
 */
export interface PodView<T extends pod<any>> {
  readonly length: number;
  readonly [index: number]: T;
  readonly __perryPodView?: never;
}

/** Compile-time size, in bytes, of a verified POD record. */
export declare function sizeof<T extends pod<any>>(): number;

/** Compile-time alignment, in bytes, of a verified POD record. */
export declare function alignof<T extends pod<any>>(): number;

/**
 * Compile-time byte offset of a field. Nested fields use a dotted path such
 * as `"header.flags"`; the path must be a string literal.
 */
export declare function offsetof<T extends pod<any>>(field: string): number;

/**
 * Owned native allocation used to create typed-array and POD views.
 *
 * @deprecated Use `arena(size)` of `@perryts/native` in a native file.
 */
export interface NativeArena {
  view(kind: typeof Int8Array, byteOffset: number, length: number): Int8Array;
  view(kind: typeof Uint8Array, byteOffset: number, length: number): Uint8Array;
  view(kind: typeof Uint8ClampedArray, byteOffset: number, length: number): Uint8ClampedArray;
  view(kind: typeof Int16Array, byteOffset: number, length: number): Int16Array;
  view(kind: typeof Uint16Array, byteOffset: number, length: number): Uint16Array;
  view(kind: typeof Int32Array, byteOffset: number, length: number): Int32Array;
  view(kind: typeof Uint32Array, byteOffset: number, length: number): Uint32Array;
  view(kind: typeof Float32Array, byteOffset: number, length: number): Float32Array;
  view(kind: typeof Float64Array, byteOffset: number, length: number): Float64Array;
  view(kind: "Int8Array", byteOffset: number, length: number): Int8Array;
  view(kind: "Uint8Array", byteOffset: number, length: number): Uint8Array;
  view(kind: "Uint8ClampedArray", byteOffset: number, length: number): Uint8ClampedArray;
  view(kind: "Int16Array", byteOffset: number, length: number): Int16Array;
  view(kind: "Uint16Array", byteOffset: number, length: number): Uint16Array;
  view(kind: "Int32Array", byteOffset: number, length: number): Int32Array;
  view(kind: "Uint32Array", byteOffset: number, length: number): Uint32Array;
  view(kind: "Float32Array", byteOffset: number, length: number): Float32Array;
  view(kind: "Float64Array", byteOffset: number, length: number): Float64Array;
  podView<T extends pod<any>>(byteOffset: number, count: number): PodView<T>;
  dispose(): void;
}

export interface NativeArenaConstructor {
  alloc(byteLength: number): NativeArena;
}

/** @deprecated Use `arena(size)` of `@perryts/native` in a native file. */
export declare const NativeArena: NativeArenaConstructor;
