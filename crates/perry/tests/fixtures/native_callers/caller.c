// Calls every function of `calc.ts` through the generated header.
// usage: caller one|threads|unguarded <rounds> <adds>
#define _POSIX_C_SOURCE 200809L
#include "calc.h"
#include <inttypes.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define SLOTS 59
#define THREADS 16

static const char NAMES[] =
    "addU8:u addU16:u addU32:u subI8:i subI16:i subI32:i mulU64:u squareU64:u subI64:i lowI64:i "
    "scaleF32:f distance:f negateTrue:u negateFalse:u isOdd:u limit:u LIMIT:u MASK:u HALF:f "
    "rowC:u rowD:u rowSum3:f rowA:u rowB:u rowC2:u rowD2:u rowE:i rowF:i rowG:i rowH:i rowI:f "
    "rowJ:f rowOk:u rowSum:f rowWide:u rowLow:i stackSize:u stackSum:f stackTop:i stackNext:i "
    "pop1:i pop2:i stackSum2:f sizeNull:u size:u square0:u square63:u bytesSum:u byte0:u "
    "byte255:u pointsMove:f pointX:f pointY:f pointId:u added:u seriesCount:u seriesRoom:u "
    "seriesLast:u seriesTotal:f";

static uint64_t f(double x) {
  uint64_t bits;
  memcpy(&bits, &x, 8);
  return bits;
}

static uint64_t i(int64_t x) { return (uint64_t)x; }

// What one round of calls returns, as 64-bit patterns. Every object and array
// of a round is its own.
static void work(uint32_t s, uint64_t *r) {
  int n = 0;
  r[n++] = addU8(200, (uint8_t)(100 + s));
  r[n++] = addU16(65535, (uint16_t)(2 + s));
  r[n++] = addU32(4294967295u, 7 + s);
  r[n++] = i(subI8(-128, (int8_t)(1 + s)));
  r[n++] = i(subI16(-32768, (int16_t)(1 + s)));
  r[n++] = i(subI32(INT32_MIN, (int32_t)(1 + s)));
  r[n++] = mulU64(UINT64_MAX, 3 + s);
  r[n++] = mulU64(UINT64_C(3000000019) + s, UINT64_C(3000000019));
  r[n++] = i(subI64(-INT64_C(9223372036854775807), 1));
  r[n++] = i(subI64(5 + (int64_t)s, INT64_C(9007199254740993)));
  r[n++] = f(scaleF32(0.1f, (float)(3 + s)));
  r[n++] = f(distance(3 + s, 4));
  r[n++] = negate(true);
  r[n++] = negate(false);
  r[n++] = isOdd(7 + s);
  r[n++] = limit();
  r[n++] = LIMIT;
  r[n++] = MASK;
  r[n++] = f(HALF);

  struct Row *row = rowNew(1000 + s);
  r[n++] = row->c;
  r[n++] = row->d;
  for (int k = 0; k < 3; k++) rowStep(row);
  r[n++] = f(rowSum(row));
  row->c = 4000000000u - s;
  row->e = -7;
  row->d = MASK - s;
  row->h = INT64_MIN + (int64_t)s;
  row->i = 2.5f;
  row->j = -0.125;
  row->ok = false;
  rowStep(row);
  r[n++] = row->a;
  r[n++] = row->b;
  r[n++] = row->c;
  r[n++] = row->d;
  r[n++] = i(row->e);
  r[n++] = i(row->f);
  r[n++] = i(row->g);
  r[n++] = i(row->h);
  r[n++] = f(row->i);
  r[n++] = f(row->j);
  r[n++] = row->ok;
  r[n++] = f(rowSum(row));
  r[n++] = rowWide(row);
  r[n++] = i(rowLow(row));
  rowFree(row);

  struct Stack *stack = stackNew();
  for (int k = 0; k < 100; k++) stackPush(stack, k * 37 - 1000 + (int32_t)s);
  r[n++] = stack->size;
  r[n++] = f(stackSum(stack));
  r[n++] = i(stack->top->value);
  r[n++] = i(stack->top->next->value);
  stack->top->next->value = -5;
  r[n++] = i(stackPop(stack));
  r[n++] = i(stackPop(stack));
  r[n++] = f(stackSum(stack));
  r[n++] = stackSize(NULL);
  r[n++] = stackSize(stack);
  stackFree(stack);

  uint32_t squares[64];
  fillSquares(squares, 64, 65530 + s);
  r[n++] = squares[0];
  r[n++] = squares[63];
  uint8_t bytes[256];
  r[n++] = fillBytes(bytes, 256, 12345 + s);
  r[n++] = bytes[0];
  r[n++] = bytes[255];
  struct Point points[8];
  for (int k = 0; k < 8; k++) {
    points[k].x = k;
    points[k].y = 2 * k + 0.5;
    points[k].id = 99;
  }
  r[n++] = f(pointsMove(points, 8, 0.25 + s));
  r[n++] = f(points[7].x);
  r[n++] = f(points[7].y);
  r[n++] = points[7].id;

  struct Series *series = seriesNew(16);
  uint32_t added = 0;
  for (uint32_t k = 0; k < 20; k++) {
    if (seriesAdd(series, 1000003 * k + s)) added++;
  }
  r[n++] = added;
  r[n++] = series->count;
  r[n++] = series->values.length;
  r[n++] = series->values.data[15];
  series->values.data[0] = 4294967295u;
  r[n++] = f(seriesTotal(series));
  seriesFree(series);
  if (n != SLOTS) abort();
}

static int64_t now(void) {
  struct timespec time;
  clock_gettime(CLOCK_MONOTONIC, &time);
  return (int64_t)time.tv_sec * 1000000000 + time.tv_nsec;
}

struct job {
  uint32_t seed;
  long rounds;
  const uint64_t *expected;
  int64_t start, end;
  long failed_round;
};

// Repeats the round of its seed and stops at the first result that is not
// the one a single thread got.
static void *repeat(void *arg) {
  struct job *job = arg;
  uint64_t r[SLOTS];
  job->start = now();
  for (long round = 0; round < job->rounds; round++) {
    work(job->seed, r);
    if (memcmp(r, job->expected, sizeof r) != 0) {
      job->failed_round = round;
      break;
    }
  }
  job->end = now();
  return NULL;
}

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static long adds;
static bool is_guarded;

static void *add(void *arg) {
  uint32_t by = *(uint32_t *)arg;
  for (long k = 0; k < adds; k++) {
    if (is_guarded) pthread_mutex_lock(&lock);
    countAdd(by);
    if (is_guarded) pthread_mutex_unlock(&lock);
  }
  return NULL;
}

static void add_on_all_threads(void) {
  pthread_t threads[THREADS];
  uint32_t by[THREADS];
  for (int t = 0; t < THREADS; t++) {
    by[t] = (uint32_t)t + 1;
    if (pthread_create(&threads[t], NULL, add, &by[t]) != 0) abort();
  }
  for (int t = 0; t < THREADS; t++) pthread_join(threads[t], NULL);
}

int main(int argc, char **argv) {
  if (argc != 4) return 2;
  const char *mode = argv[1];
  long rounds = atol(argv[2]);
  adds = atol(argv[3]);

  static uint64_t expected[THREADS][SLOTS];
  for (uint32_t s = 0; s < THREADS; s++) work(s, expected[s]);
  const char *name = NAMES;
  for (int k = 0; k < SLOTS; k++) {
    const char *colon = strchr(name, ':');
    printf("%.*s ", (int)(colon - name), name);
    if (colon[1] == 'u') printf("%" PRIu64 "\n", expected[0][k]);
    if (colon[1] == 'i') printf("%" PRId64 "\n", (int64_t)expected[0][k]);
    if (colon[1] == 'f') printf("%016" PRIx64 "\n", expected[0][k]);
    name = colon + 3;
  }
  uint64_t digest = UINT64_C(0xcbf29ce484222325);
  for (int s = 0; s < THREADS; s++) {
    for (int k = 0; k < SLOTS; k++) digest = (digest ^ expected[s][k]) * UINT64_C(0x100000001b3);
  }
  printf("digest %" PRIu64 "\n", digest);
  printf("countAdd %u\n", countAdd(5));
  printf("countAdd %u\n", countAdd(7));
  printf("countRead %u\n", countRead());
  if (strcmp(mode, "one") == 0) return 0;

  if (strcmp(mode, "unguarded") == 0) {
    uint32_t before = countRead();
    add_on_all_threads();
    printf("unguarded %u of %ld\n", countRead(), before + adds * (THREADS * (THREADS + 1) / 2));
    return 0;
  }

  pthread_t threads[THREADS];
  struct job jobs[THREADS];
  for (int t = 0; t < THREADS; t++) {
    jobs[t] = (struct job){(uint32_t)t, rounds, expected[t], 0, 0, -1};
    if (pthread_create(&threads[t], NULL, repeat, &jobs[t]) != 0) abort();
  }
  int64_t last_start = 0, first_end = INT64_MAX;
  bool agree = true;
  for (int t = 0; t < THREADS; t++) {
    pthread_join(threads[t], NULL);
    if (jobs[t].start > last_start) last_start = jobs[t].start;
    if (jobs[t].end < first_end) first_end = jobs[t].end;
    if (jobs[t].failed_round >= 0) {
      printf("thread %d differs in round %ld\n", t, jobs[t].failed_round);
      agree = false;
    }
  }
  if (agree) printf("threads %d agree\n", THREADS);
  is_guarded = true;
  add_on_all_threads();
  printf("shared %u\n", countRead());
  printf("together %" PRId64 "\n", (first_end - last_start) / 1000000);
  return 0;
}
