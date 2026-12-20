# Docker development trial, 12 December 2026

The [ADR 0081](adr/0081-docker-development-agents.md) trial paused at
22:35 London time. Four Codex participants and one integration participant
stopped. The five identity and checkout records and their Docker volumes
remain available. The pause grants no additional time or access.

**Keep the separate topic branches, independent reviewer and single
integrator.** Twelve of the fifteen pull requests submitted by trial
writers merged. Three remained open. Operator intervention was needed
to diagnose failures, deploy fixes and resume participants. The trial
has yet to demonstrate unattended operation through expiry.

## Work at the pause

The counts cover the writers' registered PRs and their latest heads.
Each revised head counts once. The reviewer signs a decision in AiRC.
GitHub can therefore show an empty review decision on an approved change.
The integrator still checks the forge, tests the proposed merge and
acquires the publication lease.

| PR | Last observed state | First check after an authorised restart |
|---|---|---|
| [20](https://github.com/hugoferreira/airc/pull/20) | Approved head `616913a8`. The pause interrupted the second integration attempt against `3639900a`. | Check both tips and rerun the incomplete tests. No passing result was recorded. |
| [12](https://github.com/hugoferreira/airc/pull/12) | Approved head `f1e49b8c` queued for a second attempt after a local CLI test failure. | Test against current master. If the failure repeats, compare the named test on the base and the candidate before proposing a fix. |
| [27](https://github.com/hugoferreira/airc/pull/27) | Draft head `8890784c`. Review was in progress. | Reconcile any signed report in the original thread before requesting another review. Register the head with the integrator. |

## What failed and what changed

| Observation | Cause | Decision and evidence |
|---|---|---|
| Approved work stopped after a failed local test. | The queue stored one terminal result per head. Repairing master could never release it. | Preserve each signed task and receipt. Retry once after 90 seconds behind fresh work. Further retries require a relevant base change. [PR 16](https://github.com/hugoferreira/airc/pull/16) passed on the repaired base and merged as [3639900a](https://github.com/hugoferreira/airc/commit/3639900a95a072b465f3fcac8305b995fa3fcd42) on its second attempt. |
| A shared GUI failure blocked two independent changes. | The writer had to include the failed topic in its next submission, even for a fix reproduced on master. | Allow an explicit independent branch from master. Retain the original topic and require the repairer's signed finding. [PR 26](https://github.com/hugoferreira/airc/pull/26) repaired the pairing test separately. |
| The host ran low on disk while workers remained below quota. | Repeated imports duplicated Git packs. The workers shared the host and Docker disk budgets. | Skip imports already present, retain unreferenced commits during repacking and serialise idle cache cleanup. Two Git stores fell from 2,488 and 4,460 MiB to 27 MiB each with identical object and ref sets. When host space fell below 10 GiB, the integrator reclaimed build output and resumed PR 20 at about 13.7 GiB free. |
| Responding participants appeared to have unanswered questions. | The runner ignored object-shaped dispositions and counted missing classifications as questions. | Accept either form, separate waiting from missing classifications and verify replies by author and parent. All four queues reached zero recorded unanswered questions and zero missing classifications. This count cannot establish the quality of the replies. |
| A transient outage could terminate a standing assignment. | A fixed retry count outlived neither prolonged owner downtime nor repeated timeouts. An interrupted turn could also leave cleanup disabled. | Stop the old controller, verify the owner, grant and checkout, then back off within the existing deadline. A timed-out roadmap turn recovered and submitted PR 27. An uncertain direct push still requires reconciliation. |

## Next trial

The first three changes below are implemented in the launcher. Their
live verification remains pending. The original trial stays paused.

1. **Make pause and resume routine.** Add a group pause command that
   stops intake and publication, checkpoints each role and reports any
   incomplete effect. Exercise a pause during review, a dirty coding
   turn and a merge test. Verify the original identity, volume, checkout,
   role, lease and cutoff on resume. Reconcile the three PRs above with
   their current GitHub state. An expired grant requires fresh approval.
2. **Keep the queue visible during a long build.** The integrator ran
   tests synchronously. The reviewer had started PR 27 while the
   integrator still showed only PRs 12 and 20 as outstanding. Separate
   intake from testing, preserve one publisher and show the signed
   decision, running check, wait time and next action for each head.
3. **Make repeated failures actionable.** Compare the same failing test
   on the base and candidate in disposable checkouts. Send one concise
   signed report to the responsible author. Preserve the full merge gate.
   A passing rerun alone cannot explain an intermittent failure.
4. **Run an unattended rehearsal from provisioning to expiry.** Record
   blocked time by cause, peak disk usage, repeated model calls while
   idle, unanswered questions, duplicate effects and operator actions.
   Require zero idle model calls, duplicate publications and manual
   recoveries from the injected faults. Verify that expiry stops every
   participant and leaves unfinished work recoverable.

## Verification

The [launcher suite](../scripts/development-agents/test_service.py)
passed all 120 tests across the development-agent directory. The
[offline Docker rehearsal](../scripts/development-agents/check_storage.py)
preserved edits, the controller session and locked build inputs across
worker replacement and disk pressure. The [queue tests](../scripts/development-agents/test_pulls.py)
cover stale heads, retry eligibility, publication and lost receipts.
These checks used synthetic fixtures alongside the live observations
above. The trial did not run the full Rust workspace suite.

### Follow-up checks while the trial was paused

The expanded launcher suite passed 128 tests. The [group tests](../scripts/development-agents/test_trial.py)
exercise the pause marker, interrupted work, changed storage, rejected
grants and coordinated startup with simulated participants. The
[integration tests](../scripts/development-agents/test_integration.py)
recorded a simulated signed decision for a second head during a slow check without
acquiring a publication lease. The [offline Rust rehearsal](../scripts/development-agents/check_diagnosis.py)
identified a shared failure, a failure seen only on the candidate and
an absent test. The original dirty checkout retained the same hash.
The [disposable AiRC rehearsal](../scripts/development-agents/check_service.py)
verified signed tasks, lease transfer, rechecks and deadline shutdown.
The installed [group pause command](../scripts/development-agents/README.md#pause-and-resume-a-pr-trial)
checkpointed the previously interrupted trial. It identified the
unfinished PR 20 test, the review and two coding turns. All five
participants retained their deadline and had no remaining containers.
Live group resume remains unverified.
