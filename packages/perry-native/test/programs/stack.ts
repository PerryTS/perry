"use native"
import { free, type u32, type u64 } from "@perryts/native"

class Item {
  value: u64 = 0n
  next: Item | null = null
}

class Stack {
  top: Item | null = null
  size: u32 = 0
}

export function createStack(): Stack {
  return new Stack()
}

export function stackSize(stack: Stack): u32 {
  return stack.size
}

export function push(stack: Stack, value: u64): void {
  const item = new Item()
  item.value = value
  item.next = stack.top
  stack.top = item
  stack.size++
}

export function pop(stack: Stack): u64 {
  const item = stack.top
  if (item === null) return 0n
  const value = item.value
  stack.top = item.next
  stack.size--
  free(item)
  return value
}

export function destroyStack(stack: Stack): void {
  while (stack.top !== null) pop(stack)
  free(stack)
}
