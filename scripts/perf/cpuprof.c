// Sampling CPU profiler, loaded with LD_PRELOAD (there is no `perf` on the machine).
// Build: gcc -O2 -shared -fPIC -o cpuprof.so cpuprof.c -lpthread
// Use:   CPUPROF_OUT=<file> LD_PRELOAD=.../cpuprof.so blaze ...   then scripts/perf/symbolize.
// CPUPROF_FROM / CPUPROF_TO (seconds after the start) keep only the samples of that part of the run.
// SIGPROF at 250 Hz of process CPU time; the table is written every 3 seconds, so that a
// process that ends with _exit still leaves a profile (at most 3 seconds short).
#define _GNU_SOURCE
#include <execinfo.h>
#include <link.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>
#define FRAMES 48
#define SLOTS (1 << 18)
typedef struct { volatile uint64_t hash; volatile uint64_t count; int depth; void *pc[FRAMES]; } Entry;
static Entry *table;
static const char *out;
static uintptr_t base;
static volatile uint64_t total, dropped;
static double from_s, to_s = 1e18;
static struct timespec started;
static __thread int inside;
static int first_object(struct dl_phdr_info *i, size_t s, void *d) { (void)s; (void)d; base = i->dlpi_addr; return 1; }
static void on_prof(int sig) {
    (void)sig;
    if (inside) return;
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    double at = (double)(now.tv_sec - started.tv_sec) + (double)(now.tv_nsec - started.tv_nsec) / 1e9;
    if (at < from_s || at > to_s) return;
    inside = 1;
    void *pc[FRAMES + 2];
    int n = backtrace(pc, FRAMES + 2) - 2;
    if (n > 0) {
        uint64_t h = 1469598103934665603ULL;
        for (int i = 0; i < n; i++) h = (h ^ (uintptr_t)pc[i + 2]) * 1099511628211ULL;
        h |= 1;
        __atomic_fetch_add(&total, 1, __ATOMIC_RELAXED);
        int p = 0;
        for (; p < 64; p++) {
            Entry *e = &table[(h + p) & (SLOTS - 1)];
            uint64_t zero = 0;
            if (__atomic_compare_exchange_n(&e->hash, &zero, h, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
                memcpy(e->pc, pc + 2, n * sizeof(void *));
                __atomic_store_n(&e->depth, n, __ATOMIC_RELEASE);
                zero = h;
            }
            if (zero == h) { __atomic_fetch_add(&e->count, 1, __ATOMIC_RELAXED); break; }
        }
        if (p == 64) __atomic_fetch_add(&dropped, 1, __ATOMIC_RELAXED);
    }
    inside = 0;
}
static void dump(void) {
    char tmp[4096];
    snprintf(tmp, sizeof tmp, "%s.tmp", out);
    FILE *f = fopen(tmp, "w");
    if (!f) return;
    fprintf(f, "TOTAL %lu DROPPED %lu\n", (unsigned long)total, (unsigned long)dropped);
    for (int i = 0; i < SLOTS; i++) {
        Entry *e = &table[i];
        int d = __atomic_load_n(&e->depth, __ATOMIC_ACQUIRE);
        if (!d) continue;
        fprintf(f, "%lu", (unsigned long)e->count);
        for (int j = 0; j < d; j++) fprintf(f, " %lx", (unsigned long)((uintptr_t)e->pc[j] - base - (j ? 1 : 0)));
        fputc('\n', f);
    }
    fclose(f);
    rename(tmp, out);
}
static void *dumper(void *a) {
    sigset_t s; sigemptyset(&s); sigaddset(&s, SIGPROF); pthread_sigmask(SIG_BLOCK, &s, NULL);
    for (;;) { sleep(3); dump(); }
    return a;
}
__attribute__((constructor)) static void start(void) {
    out = getenv("CPUPROF_OUT");
    if (!out) return;
    unsetenv("LD_PRELOAD");
    if (getenv("CPUPROF_FROM")) from_s = atof(getenv("CPUPROF_FROM"));
    if (getenv("CPUPROF_TO")) to_s = atof(getenv("CPUPROF_TO"));
    clock_gettime(CLOCK_MONOTONIC, &started);
    table = calloc(SLOTS, sizeof(Entry));
    dl_iterate_phdr(first_object, NULL);
    void *warm[4]; backtrace(warm, 4);
    struct sigaction sa; memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_prof; sa.sa_flags = SA_RESTART;
    sigaction(SIGPROF, &sa, NULL);
    struct itimerval it = {{0, 4000}, {0, 4000}};
    setitimer(ITIMER_PROF, &it, NULL);
    pthread_t t; pthread_create(&t, NULL, dumper, NULL);
}
