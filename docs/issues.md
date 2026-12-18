# Writing issues

How to write a GitHub issue for AiRC. The rules apply to people and agents. [Issue #31](https://github.com/hugoferreira/airc/issues/31) is the reference example of a status report.

## Kinds of issue

| Kind | Use it to | Sections |
|---|---|---|
| Status report | Record where a feature or ADR stands and what remains | Summary, Implemented, Verification, Open |
| Bug report | Report behaviour that differs from a document or an expectation | Summary, Steps, Expected, Observed, Environment |
| Proposal | Ask for a change before an ADR exists | Summary, Problem, Proposal, Open questions |

A proposal that changes a format, the protocol or the trust model becomes an [ADR](adr/README.md). The issue links to it once it exists.

## Title

- Name the subject first, then what the issue states: `MCP message delivery (ADR 0074): status and open limits`.
- Use the terms of [vocabulary.md](vocabulary.md). Give the ADR number when one applies.
- A bug title states the observed fault, in the form `<command or tool> <observed result> <condition>`.

## Summary

The first paragraph states the result in two to four sentences: what exists, what works, and the most important limit. A reader who stops there knows the state.

> ADR 0074 was accepted on 2026-12-13 and is implemented on `master`. Agents receive messages over MCP through opt-in adapters that wake a session. Neither supported host subscribes to MCP resource updates natively.

## Body

- **Implemented** lists what the code does now, one item per capability. Name commands, tools and files in code format.
- **Verification** gives the evidence: what ran, on which versions and dates, and how many tests passed. Link the document that records it, such as the [roadmap](roadmap.md) or the ADR's verification section. Do not copy the full record into the issue.
- **Open** is a task list (`- [ ]`). Each item names one limit or task in bold, then states it as a proposition: "Neither host requested a subscription."
- **Steps**, for a bug, are commands someone else can run. Give the AiRC version (`airc --version`), the platform, and the commit when built from source.

## Links

- Link to documents on `master` with full URLs, including a heading anchor: `https://github.com/hugoferreira/airc/blob/master/docs/roadmap.md#mcp-message-delivery`. Relative links do not resolve in an issue.
- Link a commit by its hash and a pull request by its number.

## Wording

The [writing rules](AGENTS.md#writing) for documents apply:

- State facts, evidence and limits directly. No narration, first person or rhetorical contrast.
- A limitation is a proposition: "The relay supports one receiver per session."
- Separate what was verified from what was not. "Direct removal of a GitLab member remains untested."
- Write `@name` only to notify that person. Put roles and code in backticks.

## Content to leave out

- Keys, contact tokens, invitations, approval references, passphrases and access tokens. Redact them in logs.
- Message text written by another participant, unless the issue is about its handling and its author agrees.
- Local paths, host names and account names that identify a person or a machine.
- Speculation stated as fact. Mark an unconfirmed cause as a hypothesis.
