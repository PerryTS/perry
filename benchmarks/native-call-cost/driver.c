// Times calls into libbench. The same object file is linked against Perry's
// library and against the C one, so only the library differs.
// usage: driver <scale>   prints "<name> <calls> <nanoseconds> <checksum>" per line
#define _POSIX_C_SOURCE 200809L
#include "bench.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define NOINLINE __attribute__((noinline))

static uint32_t words[4096 + 8];
static uint32_t squares[64];
static uint8_t bytes[4096];
static struct Point points[64];
static struct Item items[2];
static struct Series *series;

static uint64_t bits(double x) {
  uint64_t b;
  memcpy(&b, &x, 8);
  return b;
}

// Every loop feeds the result of a call into the next one or into the sum
// that is printed, so no call can be dropped.
NOINLINE static uint64_t run_addU32(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc = addU32(acc, (uint32_t)i);
  return acc;
}
NOINLINE static uint64_t run_addU8(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += addU8((uint8_t)acc, (uint8_t)i);
  return acc;
}
NOINLINE static uint64_t run_subI16(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += (uint32_t)subI16((int16_t)acc, (int16_t)i);
  return acc;
}
NOINLINE static uint64_t run_negate(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += negate((acc & 2) != 0) + 1u;
  return acc;
}
NOINLINE static uint64_t run_isOdd(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += isOdd(acc + (uint32_t)i) + 1u;
  return acc;
}
NOINLINE static uint64_t run_mulU64(uint64_t n) {
  uint64_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc = mulU64(acc, i | 1) + 1;
  return acc;
}
NOINLINE static uint64_t run_mulAdd(uint64_t n) {
  double acc = 1;
  for (uint64_t i = 0; i < n; i++) acc = mulAdd(acc, 0.5);
  return bits(acc);
}
NOINLINE static uint64_t run_scaleF32(uint64_t n) {
  float acc = 1;
  for (uint64_t i = 0; i < n; i++) acc = scaleF32(acc, 0.5f) + 1.0f;
  return bits(acc);
}
NOINLINE static uint64_t run_limit(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += limit();
  return acc;
}
NOINLINE static uint64_t run_itemValue(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += itemValue(&items[acc & 1]);
  return acc;
}
NOINLINE static uint64_t run_itemSet(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    itemSet(&items[i & 1], acc + (uint32_t)i);
    acc += items[0].value;
  }
  items[0].value = 3;
  items[1].value = 5;
  return acc;
}
NOINLINE static uint64_t run_itemNext(uint64_t n) {
  struct Item *item = &items[0];
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    item = itemNext(item);
    acc += item->value;
  }
  return acc;
}
NOINLINE static uint64_t run_valueOrZero(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += valueOrZero(i & 1 ? &items[acc & 1] : NULL);
  return acc;
}
NOINLINE static uint64_t run_itemInArena(uint64_t n) {
  struct Item *item = &items[0];
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    item = itemInArena(item, NULL);
    acc += item->value;
  }
  return acc;
}
NOINLINE static uint64_t run_itemNewFree(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    struct Item *item = itemNew(acc + (uint32_t)i);
    acc += item->value + (item->next == NULL);
    itemFree(item);
  }
  return acc;
}
NOINLINE static uint64_t run_first(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += first(words + (acc & 7), 8);
  return acc;
}
NOINLINE static uint64_t run_sum8(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += sum(words + (acc & 7), 8);
  return acc;
}
NOINLINE static uint64_t run_sum4096(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += sum(words + (acc & 7), 4096);
  return acc;
}
NOINLINE static uint64_t run_hash16(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc = hash(bytes + (i & 15), 16, acc);
  return acc;
}
NOINLINE static uint64_t run_hash4096(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc = hash(bytes, 4096, acc);
  return acc;
}
NOINLINE static uint64_t run_fillSquares64(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    fillSquares(squares, 64, acc);
    acc += squares[i & 63];
  }
  return acc;
}
NOINLINE static uint64_t run_pointId(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += pointId(points, 64, acc & 63);
  return acc;
}
NOINLINE static uint64_t run_pointsArea64(uint64_t n) {
  double acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += pointsArea(points + (i & 1), 62);
  return bits(acc);
}
NOINLINE static uint64_t run_seriesNewFree(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    struct Series *made = seriesNew(16);
    made->values.data[i & 15] = (uint32_t)i;
    acc += made->values.length + made->count + made->values.data[acc & 15];
    seriesFree(made);
  }
  return acc;
}
NOINLINE static uint64_t run_seriesAt(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) acc += seriesAt(series, acc & 15);
  return acc;
}
NOINLINE static uint64_t run_seriesAdd(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    series->count = (uint32_t)i & 31;
    acc += seriesAdd(series, acc) + series->count;
  }
  series->count = 16;
  for (uint32_t k = 0; k < 16; k++) series->values.data[k] = k * 2654435761u;
  return acc;
}
NOINLINE static uint64_t run_seriesTotal16(uint64_t n) {
  uint32_t acc = 1;
  for (uint64_t i = 0; i < n; i++) {
    series->values.data[i & 15] = acc;
    acc += seriesTotal(series);
  }
  for (uint32_t k = 0; k < 16; k++) series->values.data[k] = k * 2654435761u;
  return acc;
}

struct bench {
  const char *name;
  uint64_t (*run)(uint64_t);
  uint64_t calls;
};

// Calls per run at scale 1: about a tenth of a second each.
static const struct bench BENCHES[] = {
    {"addU32", run_addU32, 50000000},
    {"addU8", run_addU8, 50000000},
    {"subI16", run_subI16, 50000000},
    {"negate", run_negate, 50000000},
    {"isOdd", run_isOdd, 50000000},
    {"mulU64", run_mulU64, 50000000},
    {"mulAdd", run_mulAdd, 30000000},
    {"scaleF32", run_scaleF32, 30000000},
    {"limit", run_limit, 50000000},
    {"itemValue", run_itemValue, 30000000},
    {"itemSet", run_itemSet, 30000000},
    {"itemNext", run_itemNext, 30000000},
    {"valueOrZero", run_valueOrZero, 30000000},
    {"itemInArena", run_itemInArena, 30000000},
    {"itemNew+itemFree", run_itemNewFree, 5000000},
    {"first", run_first, 30000000},
    {"sum8", run_sum8, 20000000},
    {"sum4096", run_sum4096, 500000},
    {"hash16", run_hash16, 5000000},
    {"hash4096", run_hash4096, 20000},
    {"fillSquares64", run_fillSquares64, 5000000},
    {"pointId", run_pointId, 30000000},
    {"pointsArea62", run_pointsArea64, 1000000},
    {"seriesNew+seriesFree", run_seriesNewFree, 3000000},
    {"seriesAt", run_seriesAt, 30000000},
    {"seriesAdd", run_seriesAdd, 30000000},
    {"seriesTotal16", run_seriesTotal16, 10000000},
};

// The processor time of this program, so that waiting for a busy core is not
// counted as time of the call.
static uint64_t now(void) {
  struct timespec t;
  clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t);
  return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

int main(int argc, char **argv) {
  double scale = argc > 1 ? atof(argv[1]) : 1;
  uint32_t x = 12345;
  for (uint32_t k = 0; k < 4096 + 8; k++) words[k] = x = x * 1103515245u + 12345u;
  for (uint32_t k = 0; k < 4096; k++) bytes[k] = (uint8_t)((x = x * 1103515245u + 12345u) >> 24);
  for (uint32_t k = 0; k < 64; k++) {
    points[k].x = 1 + k * 0.5;
    points[k].y = 2 - k * 0.25;
    points[k].id = k * 7;
  }
  items[0].value = 3;
  items[0].next = &items[1];
  items[1].value = 5;
  items[1].next = &items[0];
  series = seriesNew(16);
  series->count = 16;
  for (uint32_t k = 0; k < 16; k++) series->values.data[k] = k * 2654435761u;

  for (size_t b = 0; b < sizeof BENCHES / sizeof *BENCHES; b++) {
    uint64_t calls = (uint64_t)((double)BENCHES[b].calls * scale);
    if (calls < 8) calls = 8;
    BENCHES[b].run(calls / 8);
    uint64_t start = now();
    uint64_t sum = BENCHES[b].run(calls);
    uint64_t spent = now() - start;
    printf("%s %" PRIu64 " %" PRIu64 " %016" PRIx64 "\n", BENCHES[b].name, calls, spent, sum);
  }
  seriesFree(series);
  return 0;
}
