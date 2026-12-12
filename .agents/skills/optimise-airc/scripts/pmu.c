// macOS process counters for AiRC. The sampler runs outside the measured PID.
#include <err.h>
#include <errno.h>
#include <inttypes.h>
#include <libproc.h>
#include <limits.h>
#include <mach/mach_time.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>

typedef struct {
    struct rusage_info_v4 info;
    uint64_t time;
} Sample;

static int positive(const char *s) {
    char *end;
    long n = strtol(s, &end, 10);
    if (*end || n <= 0 || n > INT_MAX)
        errx(1, "expected a positive integer");
    return (int)n;
}

static Sample sample(int pid) {
    Sample s = {0};
    if (proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t *)&s.info))
        err(1, "proc_pid_rusage for PID %d", pid);
    s.time = mach_absolute_time();
    return s;
}

static void report(int pid, Sample start, Sample end) {
    struct rusage_info_v4 a = start.info, b = end.info;
    if (a.ri_proc_start_abstime != b.ri_proc_start_abstime ||
        memcmp(a.ri_uuid, b.ri_uuid, sizeof a.ri_uuid))
        errx(1, "target changed during measurement");
    if (b.ri_instructions < a.ri_instructions || b.ri_cycles < a.ri_cycles ||
        b.ri_user_time < a.ri_user_time || b.ri_system_time < a.ri_system_time ||
        b.ri_interrupt_wkups < a.ri_interrupt_wkups || b.ri_pkg_idle_wkups < a.ri_pkg_idle_wkups)
        errx(1, "counter reset during measurement");
    mach_timebase_info_data_t tb;
    if (mach_timebase_info(&tb) != KERN_SUCCESS)
        errx(1, "cannot read timebase");
    double ns = (double)tb.numer / tb.denom;
    double cpu = (b.ri_user_time - a.ri_user_time) + (b.ri_system_time - a.ri_system_time);
    printf("{\"pid\":%d,\"seconds\":%.9f,\"cpu_ms\":%.6f,", pid,
           (end.time - start.time) * ns / 1e9, cpu * ns / 1e6);
    if (b.ri_instructions && b.ri_cycles)
        printf("\"instructions\":%" PRIu64 ",\"cycles\":%" PRIu64 ",",
               b.ri_instructions - a.ri_instructions, b.ri_cycles - a.ri_cycles);
    else
        printf("\"instructions\":null,\"cycles\":null,");
    printf("\"interrupt_wakeups\":%" PRIu64 ",\"package_idle_wakeups\":%" PRIu64
           ",\"footprint_start_bytes\":%" PRIu64 ",\"footprint_end_bytes\":%" PRIu64 "}\n",
           b.ri_interrupt_wkups - a.ri_interrupt_wkups, b.ri_pkg_idle_wkups - a.ri_pkg_idle_wkups,
           a.ri_phys_footprint, b.ri_phys_footprint);
    fflush(stdout);
}

// Consume only the benchmark's own local stdout, or paired start/stop commands.
static void windows(int pid) {
    const int idle = !pid;
    int open = 0, done = 0;
    Sample start = {0};
    char *line = NULL;
    size_t capacity = 0;
    while (getline(&line, &capacity, stdin) >= 0) {
        line[strcspn(line, "\r\n")] = 0;
        // Single-threaded libtest prefixes the first marker with the test name.
        const char prefix[] = "test benchmark_idle ... ";
        char *marker = line;
        if (idle && !strncmp(line, prefix, sizeof prefix - 1))
            marker += sizeof prefix - 1;
        const char begin[] = "idle_start pid=";
        if (idle && !strncmp(marker, begin, sizeof begin - 1)) {
            char *seconds = strstr(marker, " seconds=");
            if (!seconds) errx(1, "invalid idle marker");
            *seconds = 0;
            pid = positive(marker + sizeof begin - 1);
        } else if (!strcmp(marker, idle ? "idle_end" : "stop")) {
            if (!open) errx(1, "stop without start");
            report(pid, start, sample(pid));
            open = 0;
            done = 1;
            continue;
        } else if (idle) {
            continue;
        } else if (strcmp(line, "start")) {
            errx(1, "expected start or stop");
        }
        if (open) errx(1, "duplicate start");
        start = sample(pid);
        open = 1;
        if (!idle) {
            puts("ready");
            fflush(stdout);
        }
    }
    free(line);
    if (ferror(stdin) || open || !done) errx(1, "missing or incomplete measurement");
}

int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "--idle")) {
        windows(0);
    } else if (argc == 3) {
        int pid = positive(argv[1]);
        if (!strcmp(argv[2], "--markers")) {
            windows(pid);
        } else {
            struct timespec wait = {.tv_sec = positive(argv[2])};
            Sample start = sample(pid);
            while (nanosleep(&wait, &wait))
                if (errno != EINTR) err(1, "nanosleep");
            report(pid, start, sample(pid));
        }
    } else {
        errx(1, "usage: %s PID SECONDS | PID --markers | --idle", argv[0]);
    }
}
