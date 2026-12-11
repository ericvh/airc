# CLI process steps

[Bindings](../cli/behaviour/gherkin.rs) use named participants from the
scenario. [Thread watching](threads/watching.feature) and
[private ignores](ignores/private-chat.feature) start a pair.
[Compact invitations](compact/key-sharing.feature) start hybrid daemons.

| Example | Phase | Effect |
|---|---|---|
| `Bob restarts the daemon` | When | Stop and start the same participant with the same state directory and ordinary loopback options. |
| `Alice goes offline` | When | Stop Alice's daemon and leave it stopped. |
| `Alice sends "Review"` | Given, When | Save the returned message ID under a unique body. Add `as a reply to "Root"` to name the parent. |
| `Bob receives "Review"` | Given, Then | Wait for the saved ID and exact body in Bob's history. |

After `Bob and Alice share a second channel`, append
`in their second channel` to either message step to select that channel.
Message labels are unique across both channels.

Restart leaves route updates, retries and reads to the following steps.
Restoring a backup replaces state. Requiring peer authentication changes
startup options. Both have separate steps.
