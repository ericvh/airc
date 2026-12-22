#!/usr/bin/env bash
# Introduction under sustained loss: one fresh topology per rate.
#   loss.sh TIMEOUT_S RATE...   (writes loss-result.jsonl)
cd "$(dirname "$0")" || exit
timeout_s=$1; shift
: > loss-result.jsonl
for l in "$@"; do
  ./ft.sh down; ./ft.sh up
  if out=$(./intro.sh "$timeout_s" "$l" </dev/null 2>"loss-$l.err"); then
    echo "$out" >> loss-result.jsonl
  else
    jq -cn --argjson l "$l" --arg step "$(grep -m1 timeout "loss-$l.err")" \
      '{loss_percent:$l, result:"timeout", step:$step}' >> loss-result.jsonl
  fi
done
./ft.sh loss 0
echo "done" >> loss-result.jsonl
