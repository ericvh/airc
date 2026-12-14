---
name: optimise-airc
description: Profile and optimise AiRC desktop, daemon and transport performance. Use for idle CPU or wakeups, memory growth, slow pointer movement, scrolling or settings panes, sync and retry costs, PMU measurements, and before/after regression investigations.
---

# Optimise AiRC

Start with the symptom the user can observe. For a diagnosis, report the evidence before suggesting changes. For an optimisation, identify the dominant work, change it and repeat the same measurement. Respect explicit workload constraints throughout.

## Confirm the target

- Read the relevant crate instructions and [Rust performance guide](../../../docs/rust-development.md#performance-on-critical-paths). Check current machine load and the live process before attributing a spike. Record PID, executable path, build version, features, CPU, OS, Rust version, source revision and local modifications. Separate the GUI, daemon, build jobs and measurement process.
- Compare `git rev-parse --short=12 HEAD` with the actual `airc-gui --version`, `airc --version` and the PID and release in daemon status. The [build stamp](../../../crates/proto/build.rs) can say dirty or omit the revision outside Git. Save distinct release binaries and hashes for both variants. Check the running PID and path again after launch. A shared Cargo target can be overwritten by another build.
- Use representative data from the running local daemon for desktop work. Prefer a read-only probe or a local API proxy that permits only needed read operations and rejects writes, including read acknowledgements. Keep test preferences separate. Do not send messages, change live settings, clean a registry or restart a service just to obtain a baseline. Report aggregate counts and omit content, addresses, contacts and credentials.
- Match channel, permissions, population, visible items, viewport, scale, input path and background activity. Record empty or inaccessible panes and changes to the workload. If live data is required and unavailable, report that gap. Label any separate controlled benchmark and its limits.

## Measure the work

Collect **retired instructions and cycles** across the same boundaries, alongside the user-visible metric. Sample stacks separately to explain where work occurs. On Linux use `perf stat -e instructions,cycles -p "$pid" -- sleep 30`. On macOS use Instruments or build the [process counter reader](scripts/pmu.c) from the repository root.

```sh
probe_dir=$(mktemp -d)
xcrun clang -O2 -Wall -Wextra -Werror .agents/skills/optimise-airc/scripts/pmu.c -o "$probe_dir/pmu"
"$probe_dir/pmu" "$pid" 30
```

The reader samples `proc_pid_rusage` at the boundaries, including all threads of one PID. Each JSON row contains elapsed seconds, CPU ms, instructions, cycles, interrupt and package idle wakeups, and initial and final physical footprint in bytes. Use the measured duration. The footprint endpoints do not capture a transient peak. Reject a changed target, truncated interval or missing counters. If PMU access fails or returns null, state the limitation. Timing cannot establish instruction or cycle savings.

- For frame or operation counts, start `"$probe_dir/pmu" "$pid" --markers` once from a controller. Hold the target at the phase boundary, send `start\n` to the reader and wait for `ready`. Run exactly the measured work, pause the target, send `stop\n` and read one JSON line. Repeat for each phase and close stdin. Keep labels and actual counts with each row. Exclude setup, logging and warm-up unless measuring them.
- Divide each delta by completed frames, requests or packets. For idle use totals per second and include wakeups/s, CPU ms/s and absolute footprint. Compute IPC as instructions divided by nonzero cycles in the same interval. Fewer instructions with more cycles warrants investigation of stalls, scheduling or contention. IPC alone does not rank improvements.
- Interleave baseline and candidate processes, for example A/B/B/A. Repeat pairs, reverse pane order and report medians, spread and paired changes. Distinguish paired reductions from ratios of summed medians. Explain outliers or rerun under quieter conditions. Use [PMI attribution](../../../scripts/attribute-pmi.py) for a specific event hypothesis. Inclusive stack shares overlap.

## Desktop investigations

Follow [frame diagnostics](../../../docs/gui-development.md#frame-diagnostics) and the [pointer and pane measurements](../../../docs/gui-development.md#performance-measurements).

- Compare settled idle, pointer travel, hover dwell, active scrolling, the settling tail and idle again. Use `AIRC_GUI_FRAMES=verbose` briefly to locate repaint requests, then disable tracing for the comparison. Keep bounce during scrolling. Pinning new rows or restoring a position should not sustain animation.
- For Settings and Channel settings, enumerate the current accessible panes. The documented pane probes were temporary. Check for a current harness or drive the real workspace in a scoped probe. Separate time to first input, total work through background completion and warmed sweeps. A reproducible starting point is 30 warm-up frames then 300 measured frames over navigation and content at 1,352 × 848 points and 2× scale. Exercise populated variants such as a signed contact without submitting. Measure the whole workspace including CPU tessellation, then isolate the dialog to locate hidden work. Headless frames exclude native event delivery and GPU presentation.
- Check expensive operations before assuming the culprit. Compare shape tessellation, layout, tooltip setup and precise hit tests. Reject distant targets cheaply while preserving open tooltips, overlapping controls, focus, keyboard navigation and accessibility. Reuse [existing icon meshes](../../../crates/gui/src/icons/mesh.rs) and viewport caches. Check cache bounds and invalidation on colour, scale, geometry and content changes. Include multiple authors when identity affects layout.
- Trace deferred work to its eventual cost. Count [registry records](../../../crates/api/src/discovery.rs) separately from live daemons. Separate discovery, first collection and subsequent scans. A failed status probe alone cannot establish abandonment.
- Verify the actual interactive build accepts input, opens and closes the relevant pane, scrolls and settles. Keep an automated probe isolated and close only windows it owns. Report exactly what was tested if native interaction could not be verified.

## Daemon and transport investigations

Record live peer states, traffic, client activity and deadlines. Avoid polling the API during the window. To explain wakeups, correlate a separate scheduler trace with maintenance deadlines, retries, incoming packets and client refreshes. Compare quiet and active clients without disconnecting the user's sessions. Process counters alone cannot identify the wake source. For a controlled comparison, the [idle benchmark](../../../crates/daemon/tests/benchmark.rs) runs two loopback daemons in one process without chat messages. The reader follows its `idle_start` and `idle_end` markers. Use the same shell as above.

```sh
set -o pipefail
AIRC_BENCH_IDLE_SECONDS=24 cargo test --release --locked -p airc-daemon \
  --test benchmark benchmark_idle -- --exact --ignored --nocapture \
  | tee "$probe_dir/idle.log" | "$probe_dir/pmu" --idle
```

Check the test passed, the recorded interval matches the requested duration, and the hub's sync count in the log. The counters cover both endpoints. Choose windows spanning several maintenance cycles, or longer than the retry ceiling when studying disconnected peers. See [idle measurements](../../../docs/daemon.md#idle-measurements) and [peer retries](../../../docs/daemon.md#peer-retries).

- Distinguish waking too often from doing too much per wake. Batch maintenance on shared deadlines. Check prompt handling of inbound traffic, local requests, joins, leases, votes, key recovery and changes during sleep. Measure time to recovery alongside work saved.
- Check unreachable peers, concurrent sends, successful admission and corrected routes. Share a pending dial, back off failed attempts without per-peer timers, then build fresh sync only after admission. Recheck connection, proof and owner-only scope. Verify no sync on failed dials, one notification per shared dial and prompt retry after correction. Preserve explicit delivery, journal-before-send ordering and bounded queues.
- For retained history compare equal event counts, writer cost, footprint growth and reader cost separately. Prefer compact records, shared labels and materialising display strings on demand. Verify pagination, ordering, dropped-event accounting and send completion. A cheaper write can move cost to the reader.

## Close the comparison

Re-run relevant behavioural tests, formatting and lint checks. Record repeatable commands and anonymised results in the relevant project performance document when landing an optimisation. Give before and after values with units, variability, tradeoffs and coverage gaps. Separate measured gains from projected benefits and distinguish a tested build from a deployed one. Commit only when asked.
