// Calls the library made of `files.ts` and prints what `main.ts` prints.
#include <stdint.h>
#include <stdio.h>
#include <string.h>

uint32_t writeAndSum(uint8_t *path, uint32_t length, uint32_t blocks, uint32_t seed);
uint32_t readOver(uint8_t *path, uint32_t length);
double resize(uint8_t *path, uint32_t length);
int32_t failures(uint8_t *path, uint32_t length);
double reasons(uint8_t *path, uint32_t length, uint8_t *other, uint32_t other_length);
double flagsAndNames(uint8_t *path, uint32_t length, uint8_t *other, uint32_t other_length);
int32_t fullSync(uint8_t *path, uint32_t length);

int main(int argc, char **argv) {
  if (argc < 2) return 2;
  static char name[4096], second[4096];
  snprintf(name, sizeof name, "%s/scratch.bin", argv[1]);
  snprintf(second, sizeof second, "%s/scratch.bix", argv[1]);
  uint8_t *path = (uint8_t *)name;
  uint8_t *other = (uint8_t *)second;
  uint32_t length = (uint32_t)strlen(name) + 1;
  printf("%u %u %u\n", writeAndSum(path, length, 3, 12345), writeAndSum(path, length, 0, 1),
         writeAndSum(path, length, 17, 4000000000u));
  printf("%u\n", readOver(path, length));
  printf("%.0f\n", resize(path, length));
  printf("%d\n", failures(path, length));
  printf("%.0f\n", reasons(path, length, other, length));
  printf("%.0f\n", flagsAndNames(path, length, other, length));
  int32_t synced = fullSync(path, length);
  printf("%s\n", synced == 1 || synced == 22 ? "true" : "false");
  return 0;
}
