// macOS sampler for benchmark_attachment_delivery. One row in PID order.
// The driver sends "stop" once every recipient has verified its input.
#include <err.h>
#include <errno.h>
#include <inttypes.h>
#include <libproc.h>
#include <limits.h>
#include <mach/mach_time.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

typedef struct rusage_info_v4 Usage;

struct Process {
    int pid;
    Usage start, end;
    uint64_t peak;
};

static Usage sample(int pid) {
    Usage usage = {0};
    if (proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t *)&usage))
        err(1, "proc_pid_rusage(%d)", pid);
    return usage;
}

static void check(Usage a, Usage b) {
    if (a.ri_proc_start_abstime != b.ri_proc_start_abstime ||
        memcmp(a.ri_uuid, b.ri_uuid, sizeof a.ri_uuid) ||
        b.ri_instructions < a.ri_instructions || b.ri_cycles < a.ri_cycles ||
        b.ri_user_time < a.ri_user_time || b.ri_system_time < a.ri_system_time)
        errx(1, "target changed or counters reset");
}

int main(int argc, char **argv) {
    struct Process processes[4] = {0};
    int n = argc - 1;
    if (n < 1 || n > 4) errx(1, "expected one to four PIDs");
    mach_timebase_info_data_t tb;
    if (mach_timebase_info(&tb) != KERN_SUCCESS) errx(1, "timebase unavailable");
    double ns = (double)tb.numer / tb.denom;
    uint64_t peak = 0, count = 0, begin = mach_absolute_time();
    struct pollfd input = {.fd = STDIN_FILENO, .events = POLLIN};
    for (int i = 0; i < n; i++) {
        char *end;
        long pid = strtol(argv[i + 1], &end, 10);
        if (*end || pid <= 0 || pid > INT_MAX) errx(1, "invalid PID");
        processes[i].pid = (int)pid;
    }
    int stop = 0;
    for (;;) {
        uint64_t sum = 0;
        for (int i = 0; i < n; i++) {
            struct Process *p = &processes[i];
            p->end = sample(p->pid);
            if (!count) p->start = p->end;
            uint64_t bytes = p->end.ri_phys_footprint;
            if (p->peak < bytes) p->peak = bytes;
            sum += bytes;
        }
        if (peak < sum) peak = sum;
        count++;
        if (stop) break;
        if (count == 1) {
            puts("ready");
            fflush(stdout);
        }
        stop = poll(&input, 1, 1);
        if (stop < 0) {
            if (errno != EINTR) err(1, "poll");
            stop = 0;
        }
    }
    double ms = (mach_absolute_time() - begin) * ns / 1e6;
    char line[16];
    if (!fgets(line, sizeof line, stdin) || strcmp(line, "stop\n"))
        errx(1, "incomplete transfer");
    if (!fgets(line, sizeof line, stdin) || strcmp(line, "drained\n"))
        errx(1, "missing drain confirmation");
    usleep(250000);
    printf("{\"ms\":%.3f,\"samples\":%" PRIu64 ",\"peak\":%" PRIu64 ",\"processes\":[",
           ms, count, peak);
    for (int i = 0; i < n; i++) {
        struct Process p = processes[i];
        Usage a = p.start, b = p.end, c = sample(p.pid);
        check(a, b);
        check(b, c);
        double cpu = b.ri_user_time - a.ri_user_time + b.ri_system_time - a.ri_system_time;
        printf("%s{\"pid\":%d,\"cpu_ms\":%.3f,", i ? "," : "", p.pid, cpu * ns / 1e6);
        if (b.ri_instructions && b.ri_cycles)
            printf("\"instructions\":%" PRIu64 ",\"cycles\":%" PRIu64 ",",
                   b.ri_instructions - a.ri_instructions, b.ri_cycles - a.ri_cycles);
        else
            printf("\"instructions\":null,\"cycles\":null,");
        printf("\"start\":%" PRIu64 ",\"peak\":%" PRIu64 ",\"settled\":%" PRIu64 "}",
               a.ri_phys_footprint, p.peak, c.ri_phys_footprint);
    }
    puts("]}");
}
