# Node sub-channel steps

The [simulator bindings](../sim/behaviour/gherkin/subchannels.rs) use the
channel and participants established in the scenario.

- `Given Ben creates the sub-channel "web"` saves the new sub-channel ID
  under its path. Add `under "parent"` to name a parent created earlier.
  The child then has the path `parent.web`.
- `Given Ben subscribes to "web"` sets up a subscription. Use
  `When Ben subscribes to "web"` to exercise the subscription itself.

See [forge links](sim/subchannels/forge.feature) and
[subscriptions](sim/subchannels/subscriptions.feature). Synchronization
remains a separate step.
