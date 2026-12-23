#!/usr/bin/env bash
# After loss is removed: approve pending requests and report each 15 s
# until the introducer reports Delivered, for up to LIMIT_S.
cd "$(dirname "$0")" || exit
LIMIT=${1:-600}
ALICE=$(./ft.sh cli alice daemon status | jq -r .result.identity)
s=$(date +%s)
while [ $(( $(date +%s) - s )) -le "$LIMIT" ]; do
  for p in bob charlie; do
    req=$(./ft.sh cli $p contact requests | jq -r '[.result.requests[] | select(.approved == false)][0].request // empty')
    [ -n "$req" ] && ./ft.sh cli $p contact accept "$req" --trust-introducer "$ALICE" >/dev/null
  done
  line=$(jq -cn --argjson t $(( $(date +%s) - s )) \
    --argjson a "$(./ft.sh cli alice contact introductions | jq -c '[.result.outgoing[].status]')" \
    --argjson b "$(./ft.sh cli bob contact introductions | jq -c '.result.handoffs | length')" \
    --argjson c "$(./ft.sh cli charlie contact introductions | jq -c '.result.handoffs | length')" \
    '{t_s:$t, alice:$a, bob_handoffs:$b, charlie_handoffs:$c}')
  echo "$line"
  echo "$line" | jq -e '.alice == ["Delivered"]' >/dev/null && exit 0
  sleep 15
done
exit 1
