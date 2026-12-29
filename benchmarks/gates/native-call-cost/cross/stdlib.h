// For `callcost.sh inspect` only, as stdint.h beside it.
#pragma once
#include <stddef.h>
void *malloc(size_t size);
void *calloc(size_t count, size_t size);
void free(void *memory);
