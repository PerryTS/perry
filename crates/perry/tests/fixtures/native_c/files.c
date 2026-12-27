// What `files.ts` does, written in C.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

#ifndef F_FULLFSYNC
#define F_FULLFSYNC -1
#endif
#ifdef __APPLE__
int fdatasync(int fd); // in the library, but not in the headers
#endif

static uint32_t next(uint32_t x) {
  x ^= x << 13;
  x ^= x >> 17;
  return x ^ (x << 5);
}

static uint32_t write_and_sum(const char *path, uint32_t blocks, uint32_t seed) {
  int fd = creat(path, 0644);
  if (fd < 0) return 0;
  static uint8_t block[4096];
  uint32_t x = seed;
  for (uint32_t b = 0; b < blocks; b++) {
    for (uint32_t i = 0; i < 4096; i++) {
      x = next(x);
      block[i] = (uint8_t)(x >> 24);
    }
    if (pwrite(fd, block, 4096, (off_t)b * 4096) < 0) return 0;
  }
  fsync(fd);
  close(fd);
  int again = open(path, O_RDONLY, 0);
  uint32_t sum = 0;
  for (uint32_t b = 0; b < blocks; b++) {
    ssize_t got = pread(again, block, 4096, (off_t)(blocks - 1 - b) * 4096);
    for (ssize_t i = 0; i < got; i++) sum += block[i];
  }
  close(again);
  unlink(path);
  return sum;
}

static uint32_t read_over(const char *path) {
  int fd = creat(path, 0644);
  uint8_t bytes[4] = {200, 0, 0, 0};
  if (pwrite(fd, bytes, 4, 0) < 0) return 0;
  close(fd);
  int again = open(path, O_RDONLY, 0);
  bytes[0] = 7;
  uint32_t before = bytes[0];
  ssize_t got = pread(again, bytes, 4, 0);
  uint32_t after = bytes[0];
  close(again);
  unlink(path);
  return (uint32_t)got * 1000000 + before * 1000 + after;
}

static double resize(const char *path) {
  int fd = creat(path, 0644);
  uint8_t bytes[8];
  for (int i = 0; i < 8; i++) bytes[i] = (uint8_t)(i + 1);
  double all = 0;
  all += (double)write(fd, bytes, 8);
  all += (double)write(fd, bytes, 3) * 10;
  all += (ftruncate(fd, 5) + 1) * 100;
  close(fd);
  int again = open(path, O_RDONLY, 0);
  all += (double)read(again, bytes, 2) * 1000;
  all += (double)read(again, bytes, 8) * 10000;
  all += (double)read(again, bytes, 8) * 100000;
  all += (double)pread(again, bytes, 8, 4) * 1000000;
  all += bytes[0] * 10000000.0;
  close(again);
  unlink(path);
  return all;
}

static int failures(const char *path) {
  uint8_t bytes[1] = {0};
  int all = open(path, O_RDONLY, 0) + unlink(path) + close(-1) + fsync(-1) + ftruncate(-1, 0);
  all += (int)pread(-1, bytes, 1, 0) + (int)pwrite(-1, bytes, 1, 0);
  all += (int)read(-1, bytes, 1) + (int)write(-1, bytes, 1);
  return all;
}

static int reasons(const char *path, const char *other) {
  int fd = open(path, O_RDWR | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
  if (fd < 0) return -1;
  int all = 0;
  if (open(path, O_WRONLY | O_CREAT | O_EXCL, 0644) == -1) all = errno;
  if (open(other, O_RDONLY, 0) == -1) all = all * 100 + errno;
  if (rename(other, path) == -1) all = all * 100 + errno;
  if (fdatasync(-1) == -1) all = all * 10 + errno;
  if (fsync(-1) == -1) all = all * 10 + errno;
  if (close(-1) == -1) all = all * 10 + errno;
  close(fd);
  unlink(path);
  return all;
}

static int flags_and_names(const char *path, const char *other) {
  uint8_t bytes[8];
  for (int i = 0; i < 8; i++) bytes[i] = (uint8_t)(i + 1);
  int all = 0;
  int first = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644);
  all += (int)write(first, bytes, 8);
  close(first);
  int end = open(path, O_WRONLY | O_APPEND | O_DSYNC, 0);
  all += (int)write(end, bytes, 3) * 10;
  close(end);
  int both = open(path, O_RDWR | O_SYNC, 0);
  all += (int)pread(both, bytes, 8, 6) * 100;
  all += bytes[2] * 1000;
  all += (fdatasync(both) + 1) * 10000;
  close(both);
  all += (rename(path, other) + 1) * 100000;
  if (open(path, O_RDONLY, 0) == -1) all += 1000000;
  int cut = open(other, O_RDWR | O_TRUNC, 0);
  all += (int)read(cut, bytes, 8) + 10000000;
  close(cut);
  unlink(other);
  return all;
}

static int full_sync(const char *path) {
  int fd = creat(path, 0644);
  int why = fcntl(fd, F_FULLFSYNC, 0) == 0 ? 1 : errno;
  close(fd);
  unlink(path);
  return why;
}

int main(int argc, char **argv) {
  if (argc < 2) return 2;
  static char path[4096], other[4096];
  snprintf(path, sizeof path, "%s/scratch.bin", argv[1]);
  snprintf(other, sizeof other, "%s/scratch.bix", argv[1]);
  printf("%u %u %u\n", write_and_sum(path, 3, 12345), write_and_sum(path, 0, 1),
         write_and_sum(path, 17, 4000000000u));
  printf("%u\n", read_over(path));
  printf("%.0f\n", resize(path));
  printf("%d\n", failures(path));
  printf("%d\n", reasons(path, other));
  printf("%d\n", flags_and_names(path, other));
  int synced = full_sync(path);
  printf("%s\n", synced == 1 || synced == 22 ? "true" : "false");
  return 0;
}
