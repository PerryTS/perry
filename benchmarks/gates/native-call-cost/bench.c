// The functions of bench.ts, written by hand against the header that Perry
// wrote for bench.ts. Each does what the TypeScript does and no more.
#include "bench.h"
#include <stdlib.h>

uint32_t addU32(uint32_t a, uint32_t b) { return a + b; }
uint8_t addU8(uint8_t a, uint8_t b) { return (uint8_t)(a + b); }
int16_t subI16(int16_t a, int16_t b) { return (int16_t)(a - b); }
bool negate(bool x) { return !x; }
bool isOdd(uint32_t x) { return (x & 1) == 1; }
uint64_t mulU64(uint64_t a, uint64_t b) { return a * b; }
double mulAdd(double a, double b) { return a * b + 1; }
float scaleF32(float x, float by) { return x * by; }
uint32_t limit(void) { return LIMIT; }

uint32_t itemValue(struct Item *item) { return item->value; }
void itemSet(struct Item *item, uint32_t value) { item->value = value; }
struct Item *itemNext(struct Item *item) { return item->next; }
uint32_t valueOrZero(struct Item *item) { return item == NULL ? 0 : item->value; }
struct Item *itemInArena(struct Item *item, struct perry_arena *memory) {
  (void)memory;
  return item->next;
}
struct Item *itemNew(uint32_t value) {
  struct Item *item = malloc(sizeof *item);
  item->value = 0;
  item->next = NULL;
  item->value = value;
  return item;
}
void itemFree(struct Item *item) { free(item); }

uint32_t first(uint32_t *values, uint32_t values_length) {
  (void)values_length;
  return values[0];
}
uint32_t sum(uint32_t *values, uint32_t values_length) {
  uint32_t total = 0;
  for (uint32_t i = 0; i < values_length; i++) total += values[i];
  return total;
}
uint32_t hash(uint8_t *bytes, uint32_t bytes_length, uint32_t seed) {
  uint32_t state = seed;
  for (uint32_t i = 0; i < bytes_length; i++) state = (state ^ bytes[i]) * 16777619u;
  return state;
}
void fillSquares(uint32_t *out, uint32_t out_length, uint32_t from) {
  for (uint32_t i = 0; i < out_length; i++) out[i] = (from + i) * (from + i);
}
uint32_t pointId(struct Point *points, uint32_t points_length, uint32_t at) {
  (void)points_length;
  return points[at].id;
}
double pointsArea(struct Point *points, uint32_t points_length) {
  double area = 0;
  for (uint32_t i = 0; i < points_length; i++) area += points[i].x * points[i].y;
  return area;
}

struct Series *seriesNew(uint32_t room) {
  struct Series *series = malloc(sizeof *series);
  series->count = 0;
  series->values.data = calloc(room, sizeof(uint32_t));
  series->values.length = room;
  return series;
}
void seriesFree(struct Series *series) {
  free(series->values.data);
  free(series);
}
uint32_t seriesAt(struct Series *series, uint32_t at) { return series->values.data[at]; }
bool seriesAdd(struct Series *series, uint32_t value) {
  // In C the store into the array may change series->count, both being
  // uint32_t. In TypeScript an array element is never a field, and the local
  // says the same here.
  uint32_t count = series->count;
  if (count >= series->values.length) return false;
  series->values.data[count] = value;
  series->count = count + 1;
  return true;
}
uint32_t seriesTotal(struct Series *series) {
  uint32_t total = 0;
  for (uint32_t i = 0; i < series->count; i++) total += series->values.data[i];
  return total;
}
