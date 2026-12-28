// Calls a library whose function starts 8 threads, through the generated
// header. usage: pool_caller one|threads <rounds>
#include "pool.h"
#include <inttypes.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define VALUES 8000
#define SEEDS 3
#define THREADS 16

static void fill(uint32_t *values, uint32_t seed) {
  for (uint32_t i = 0; i < VALUES; i++) values[i] = (i + seed) * UINT32_C(2654435761);
}

struct caller {
  pthread_t thread;
  uint32_t rounds;
  // One counter for all callers. The library adds to it with atomic
  // instructions, which is what C's `_Atomic` is.
  _Atomic uint32_t *counter;
  uint32_t expected[SEEDS];
  int wrong;
};

static void *call(void *argument) {
  struct caller *caller = argument;
  uint32_t *values = malloc(VALUES * sizeof *values);
  for (uint32_t round = 0; round < caller->rounds; round++) {
    uint32_t seed = round % SEEDS;
    fill(values, seed);
    uint32_t sum = sumOn8(values, VALUES, (uint32_t *)caller->counter, 1);
    if (sum != caller->expected[seed]) caller->wrong++;
  }
  free(values);
  return NULL;
}

int main(int argc, char **argv) {
  if (argc != 3) return 2;
  uint32_t rounds = (uint32_t)strtoul(argv[2], NULL, 10);
  _Atomic uint32_t counter = 0;
  uint32_t expected[SEEDS];
  uint32_t *values = malloc(VALUES * sizeof *values);
  for (uint32_t seed = 0; seed < SEEDS; seed++) {
    fill(values, seed);
    expected[seed] = sumOn8(values, VALUES, (uint32_t *)&counter, 1);
    printf("sum %" PRIu32 " %" PRIu32 "\n", seed, expected[seed]);
  }
  free(values);
  printf("counter %" PRIu32 "\n", atomic_load(&counter));
  if (strcmp(argv[1], "threads") != 0) return 0;

  static struct caller callers[THREADS];
  for (int t = 0; t < THREADS; t++) {
    callers[t].rounds = rounds;
    callers[t].counter = &counter;
    memcpy(callers[t].expected, expected, sizeof expected);
    if (pthread_create(&callers[t].thread, NULL, call, &callers[t]) != 0) return 3;
  }
  int wrong = 0;
  for (int t = 0; t < THREADS; t++) {
    pthread_join(callers[t].thread, NULL);
    wrong += callers[t].wrong;
  }
  printf("threads %d wrong %d\n", THREADS, wrong);
  printf("shared %" PRIu32 "\n", atomic_load(&counter));
  return wrong == 0 ? 0 : 1;
}
