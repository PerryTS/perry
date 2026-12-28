/*
 * C side of the native gate kernels K1-K9. Usage: kernels <name> <iters> <seed>
 * Prints "<name> <iters> <checksum>". The TypeScript side (kernels.ts) must
 * print the same line.
 *
 * Fairness rule: both compilers know the same things. The iteration count and
 * the seed come from argv on both sides, every kernel's input or starting
 * state depends on the seed, and every result reaches the printed checksum.
 * Sizes, masks and constants are literals on both sides.
 */
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

/* -DFORCE_SOFT_CRC selects the software path, so the runner can check that it
 * matches the hardware path. */
#if defined(FORCE_SOFT_CRC)
#define CRC_HW 0
#elif defined(__ARM_FEATURE_CRC32)
#include <arm_acle.h>
#define CRC_HW 1
#elif defined(__SSE4_2__)
#include <nmmintrin.h>
#define CRC_HW 1
#else
#define CRC_HW 0
#endif

static uint32_t lcg(uint32_t x) { return x * 1103515245u + 12345u; }

/* K1: 256 sorted pages of 4096 u32 keys; one binary search per op. */
static uint64_t k1_search(const uint32_t *u, uint64_t n, uint32_t seed) {
    uint32_t x = seed, s = 0;
    for (uint64_t i = 0; i < n; i++) {
        x = lcg(x);
        uint32_t b = ((x >> 8) & 255) << 12, k = (x >> 16) & 4095, lo = 0, hi = 4096;
        while (lo < hi) {
            uint32_t m = (lo + hi) >> 1;
            if (u[b + m] < k) lo = m + 1; else hi = m;
        }
        s += lo;
    }
    return s;
}

static void fill_pages(uint32_t *u) {
    for (uint32_t i = 0; i < (1u << 20); i++) u[i] = (i & 4095);
}

/* K2: sequential u32 read over a 4 MB region. */
static void fill_k2(uint32_t *u, uint32_t seed) {
    for (uint32_t i = 0; i < (1u << 20); i++) u[i] = (i * 0x85EBCA6Bu) ^ seed;
}

/* The masked index is written as a byte offset, the form in which Perry addresses
 * a typed-array element. For u[i & 0xfffff] clang guards its vector loop with
 * n <= 2^20 and runs the scalar loop at the counts measured here; for the byte
 * offset it needs no guard. Both sides express the same computation, so C gets
 * the form its optimizer handles. */
static uint64_t k2_seq(const uint32_t *u, uint64_t n) {
    const char *base = (const char *)u;
    uint32_t s = 0;
    for (uint64_t i = 0; i < n; i++) s += *(const uint32_t *)(base + ((i & 0xfffff) << 2));
    return s;
}

/* K3: 64-bit FNV-1a step per op over a byte stream. */
static uint64_t k3_fnv(uint64_t n, uint32_t seed) {
    uint64_t h = 0xcbf29ce484222325ull ^ seed;
    for (uint64_t i = 0; i < n; i++) h = (h ^ (i & 255)) * 0x100000001b3ull;
    return h;
}

/* K4: seq_cst atomic load, matching Atomics.load. */
static uint64_t k4_atomic(const _Atomic uint32_t *u, uint64_t n) {
    uint32_t s = 0;
    for (uint64_t i = 0; i < n; i++) s += atomic_load_explicit(&u[i & 1023], memory_order_seq_cst);
    return s;
}

/* K5: rows of 32 bytes; header 12 bytes (id, lsn, n as u32), a and b are u32
 * fields at offsets 12 and 16. One row read per op. */
static uint64_t k5_row(const uint8_t *buf, uint64_t n, uint32_t seed) {
    uint32_t x = seed, s = 0;
    for (uint64_t i = 0; i < n; i++) {
        x = lcg(x);
        const uint8_t *row = buf + (((x >> 8) & 32767) << 5);
        uint32_t a, b;
        memcpy(&a, row + 12, 4);
        memcpy(&b, row + 16, 4);
        s += a ^ b;
    }
    return s;
}

/* K6: CRC-32C of a 16 KB page, raw register chained page to page. */
static uint32_t crc_table[256];

static void crc_init(void) {
    for (uint32_t i = 0; i < 256; i++) {
        uint32_t c = i;
        for (int k = 0; k < 8; k++) c = (c & 1) ? (c >> 1) ^ 0x82F63B78u : c >> 1;
        crc_table[i] = c;
    }
}

#if !CRC_HW
static uint32_t crc32c_sw(uint32_t crc, const uint8_t *p, size_t n) {
    for (size_t i = 0; i < n; i++) crc = (crc >> 8) ^ crc_table[(crc ^ p[i]) & 255];
    return crc;
}
#endif

static uint32_t crc32c_page(uint32_t crc, const uint8_t *p) {
#if CRC_HW
    for (size_t i = 0; i < 16384; i += 8) {
        uint64_t w;
        memcpy(&w, p + i, 8);
#if defined(__ARM_FEATURE_CRC32)
        crc = __crc32cd(crc, w);
#else
        crc = (uint32_t)_mm_crc32_u64(crc, w);
#endif
    }
    return crc;
#else
    return crc32c_sw(crc, p, 16384);
#endif
}

static uint64_t k6_crc(const uint8_t *page, uint64_t n) {
    uint32_t crc = 0xFFFFFFFFu;
    for (uint64_t i = 0; i < n; i++) crc = crc32c_page(crc, page);
    return crc;
}

/* K7: 1,024 batches of 1,024 u32 rows; each op filters one batch and sums the
 * values above 2048. The batch sum is 64-bit, as a TypeScript sum of uint32
 * values is exact and Perry holds it in an i64. */
static uint64_t k7_filter(const uint32_t *col, uint64_t n) {
    uint64_t s = 0;
    for (uint64_t i = 0; i < n; i++) {
        const uint32_t *b = col + ((i & 1023) << 10);
        uint64_t acc = 0;
        for (int j = 0; j < 1024; j++) {
            uint32_t v = b[j];
            acc += (v > 2048) ? v : 0;
        }
        s += acc;
    }
    return s;
}

/* K8: eight threads append 16-byte records (lsn, tid, index, hash) to one ring.
 * A fetch-add reserves the LSN. The hash depends only on the thread and index.
 * The work is done in rounds of at most LOG_RECORDS records: a round starts
 * the counter at 0, starts and joins the threads, and adds the hashes slot by
 * slot. No slot is written twice in a round, so the checksum does not depend
 * on the schedule. The index starts at 0 in every round. kernels.ts computes
 * the same record with 32-bit Math.imul. */
#define LOG_RECORDS (1u << 20)
#define LOG_THREADS 8
static uint32_t log_ring[LOG_RECORDS * 4];
static _Atomic uint32_t log_lsn;

struct log_job { uint64_t n; uint32_t tid; };

static void *log_thread(void *p) {
    const struct log_job *j = p;
    for (uint64_t i = 0; i < j->n; i++) {
        uint32_t lsn = atomic_fetch_add_explicit(&log_lsn, 1, memory_order_relaxed);
        uint32_t h = ((j->tid * 0x9E3779B1u) ^ (uint32_t)i) * 0x85EBCA6Bu;
        uint32_t *rec = &log_ring[(lsn & (LOG_RECORDS - 1)) * 4];
        rec[0] = lsn;
        rec[1] = j->tid;
        rec[2] = (uint32_t)i;
        rec[3] = h;
    }
    return NULL;
}

static uint64_t k8_log(uint64_t n) {
    pthread_t th[LOG_THREADS];
    struct log_job jobs[LOG_THREADS];
    uint64_t sum = 0;
    for (uint64_t left = n; left > 0;) {
        uint64_t round = left < LOG_RECORDS ? left : LOG_RECORDS;
        left -= round;
        atomic_store(&log_lsn, 0);
        for (uint32_t t = 0; t < LOG_THREADS; t++) {
            jobs[t].n = round / LOG_THREADS;
            jobs[t].tid = t;
            pthread_create(&th[t], NULL, log_thread, &jobs[t]);
        }
        for (uint32_t t = 0; t < LOG_THREADS; t++) pthread_join(th[t], NULL);
        uint32_t total = atomic_load(&log_lsn);
        for (uint32_t slot = 0; slot < total; slot++) sum += log_ring[slot * 4 + 3];
    }
    return sum;
}

/* K9: B+ tree with 16 KB pages (4096 u32 words). Word 0 kind (0 internal,
 * 1 leaf), word 1 count, word 2 next leaf, pairs from word 4. Internal pairs
 * are (separator, child page); entry 0's separator is 0. Keys are unique: the
 * LCG has full period over u32. Each op inserts one key and looks it up. */
#define PAGE_WORDS 4096u
/* One insert may briefly hold PAGE_CAP + 1 pairs before the split. */
#define PAGE_CAP ((PAGE_WORDS - 6) / 2)
#define MAX_PAGES (1u << 13)
static uint32_t *tree_pages;
static uint32_t tree_next_page, tree_root;

static uint32_t new_page(uint32_t kind) {
    uint32_t p = tree_next_page++;
    uint32_t *g = tree_pages + (uint64_t)p * PAGE_WORDS;
    g[0] = kind;
    g[1] = 0;
    g[2] = 0;
    return p;
}

static uint32_t child_index(const uint32_t *g, uint32_t k) {
    uint32_t lo = 1, hi = g[1];
    while (lo < hi) {
        uint32_t m = (lo + hi) >> 1;
        if (g[4 + 2 * m] <= k) lo = m + 1; else hi = m;
    }
    return lo - 1;
}

static uint32_t leaf_lower(const uint32_t *g, uint32_t k) {
    uint32_t lo = 0, hi = g[1];
    while (lo < hi) {
        uint32_t m = (lo + hi) >> 1;
        if (g[4 + 2 * m] < k) lo = m + 1; else hi = m;
    }
    return lo;
}

static void insert_at(uint32_t *g, uint32_t pos, uint32_t k, uint32_t v) {
    memmove(g + 4 + 2 * (pos + 1), g + 4 + 2 * pos, (g[1] - pos) * 8);
    g[4 + 2 * pos] = k;
    g[5 + 2 * pos] = v;
    g[1]++;
}

static void tree_insert(uint32_t k, uint32_t v) {
    uint32_t path[16], idx[16], depth = 0, p = tree_root;
    for (;;) {
        uint32_t *g = tree_pages + (uint64_t)p * PAGE_WORDS;
        if (g[0] == 1) break;
        uint32_t i = child_index(g, k);
        path[depth] = p;
        idx[depth++] = i;
        p = g[5 + 2 * i];
    }
    uint32_t *g = tree_pages + (uint64_t)p * PAGE_WORDS;
    insert_at(g, leaf_lower(g, k), k, v);
    if (g[1] <= PAGE_CAP) return;

    uint32_t mid = g[1] / 2;
    uint32_t q = new_page(1);
    uint32_t *h = tree_pages + (uint64_t)q * PAGE_WORDS;
    memcpy(h + 4, g + 4 + 2 * mid, (g[1] - mid) * 8);
    h[1] = g[1] - mid;
    g[1] = mid;
    h[2] = g[2];
    g[2] = q;
    uint32_t sep = h[4];
    uint32_t right = q;

    while (depth > 0) {
        depth--;
        uint32_t pp = path[depth];
        uint32_t *pg = tree_pages + (uint64_t)pp * PAGE_WORDS;
        insert_at(pg, idx[depth] + 1, sep, right);
        if (pg[1] <= PAGE_CAP) return;
        uint32_t m = pg[1] / 2;
        uint32_t r = new_page(0);
        uint32_t *rg = tree_pages + (uint64_t)r * PAGE_WORDS;
        memcpy(rg + 4, pg + 4 + 2 * m, (pg[1] - m) * 8);
        rg[1] = pg[1] - m;
        pg[1] = m;
        sep = rg[4];
        rg[4] = 0;
        right = r;
    }
    uint32_t root = new_page(0);
    uint32_t *rg = tree_pages + (uint64_t)root * PAGE_WORDS;
    rg[4] = 0;
    rg[5] = tree_root;
    rg[6] = sep;
    rg[7] = right;
    rg[1] = 2;
    tree_root = root;
}

static uint32_t tree_lookup(uint32_t k, uint32_t *found) {
    uint32_t p = tree_root;
    for (;;) {
        const uint32_t *g = tree_pages + (uint64_t)p * PAGE_WORDS;
        if (g[0] == 1) {
            uint32_t i = leaf_lower(g, k);
            *found = (i < g[1] && g[4 + 2 * i] == k);
            return *found ? g[5 + 2 * i] : 0;
        }
        p = g[5 + 2 * child_index(g, k)];
    }
}

static uint64_t k9_btree(uint64_t n, uint32_t seed) {
    tree_pages = calloc((size_t)MAX_PAGES * PAGE_WORDS, sizeof(uint32_t));
    tree_next_page = 0;
    tree_root = new_page(1);
    uint32_t x = seed, s = 0;
    for (uint64_t i = 0; i < n; i++) {
        x = lcg(x);
        tree_insert(x, (uint32_t)i);
        uint32_t found, v = tree_lookup(x, &found);
        s += v + found;
    }
    free(tree_pages);
    return s;
}

#ifdef SELFTEST
/* run_gate.py --self-test only. A dependent chain of loads, so the loop is
 * bound by load latency, built three ways. SELFTEST_SPAN_BITS sets how many
 * words the chain wanders over: 12 (16 KB) stays in L1, 16 (256 KB) spills to
 * L2, with the same instructions. SELFTEST_EXTRA=1 adds independent ALU
 * work, which hides in the latency: more instructions, about the same time.
 * The span is read from a volatile so every build compiles to the same loop. */
#define SELFTEST_WORDS (1u << 16)
static volatile uint32_t selftest_span_bits = SELFTEST_SPAN_BITS;

static uint64_t selftest_kernel(const uint32_t *u, uint64_t n) {
    uint32_t mask = (1u << selftest_span_bits) - 1, s = 0, t = 0;
    for (uint64_t i = 0; i < n; i++) {
        s = u[(s ^ (uint32_t)i) & mask];
#if SELFTEST_EXTRA
        t ^= ((uint32_t)i * 0x9E3779B1u) + ((uint32_t)i >> 3);
#endif
    }
    return s + t;
}
#endif

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "usage: %s <kernel> <iterations> <seed>\n", argv[0]);
        return 2;
    }
    const char *name = argv[1];
    uint64_t n = strtoull(argv[2], NULL, 10);
    uint32_t seed = (uint32_t)strtoul(argv[3], NULL, 10);
    uint64_t r = 0;
    crc_init();
    if (!strcmp(name, "k1_private")) {
        uint32_t *u = malloc(4u << 20);
        fill_pages(u);
        r = k1_search(u, n, seed);
    } else if (!strcmp(name, "k2_seq_u32")) {
        uint32_t *u = malloc(4u << 20);
        fill_k2(u, seed);
        r = k2_seq(u, n);
    } else if (!strcmp(name, "k1_shared")) {
        uint32_t *u = mmap(NULL, 4u << 20, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0);
        fill_pages(u);
        r = k1_search(u, n, seed);
    } else if (!strcmp(name, "k3_fnv64")) {
        r = k3_fnv(n, seed);
    } else if (!strcmp(name, "k4_atomic_load")) {
        _Atomic uint32_t *u = malloc(4096);
        for (uint32_t i = 0; i < 1024; i++) atomic_store(&u[i], i * 2654435761u ^ seed);
        r = k4_atomic(u, n);
    } else if (!strcmp(name, "k5_row_field")) {
        uint8_t *buf = malloc(1u << 20);
        for (uint32_t i = 0; i < (1u << 20); i++) buf[i] = (uint8_t)(i * 131 + 7 + seed);
        r = k5_row(buf, n, seed);
    } else if (!strcmp(name, "k6_crc32c_page")) {
        uint8_t *page = malloc(16384);
        for (uint32_t i = 0; i < 16384; i++) page[i] = (uint8_t)(i * 7 + (i >> 8) + seed);
        r = k6_crc(page, n);
    } else if (!strcmp(name, "k7_filter_sum")) {
        uint32_t *col = malloc(4u << 20);
        for (uint32_t i = 0; i < (1u << 20); i++) col[i] = (i * 37u + (i >> 10) + seed) & 4095;
        r = k7_filter(col, n);
    } else if (!strcmp(name, "k8_log_append")) {
        r = k8_log(n);
    } else if (!strcmp(name, "k9_btree")) {
        r = k9_btree(n, seed);
#ifdef SELFTEST
    } else if (!strcmp(name, "selftest")) {
        uint32_t *u = malloc(4ull * SELFTEST_WORDS);
        for (uint32_t i = 0; i < SELFTEST_WORDS; i++) u[i] = (i * 0x85EBCA6Bu) ^ seed;
        r = selftest_kernel(u, n);
#endif
    } else {
        fprintf(stderr, "unknown kernel %s\n", name);
        return 2;
    }
    printf("%s %llu %llu\n", name, (unsigned long long)n, (unsigned long long)r);
    return 0;
}
