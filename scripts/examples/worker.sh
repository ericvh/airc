#!/bin/sh
# An agent that answers task requests addressed to it, using the stable
# tab-separated output of 'airc --plain'.
#
#   worker.sh STATE_DIR [COUNT]
#
# Answers COUNT requests (default 1) and exits. Each request's text is
# answered with the same text in upper case. AIRC names the binary.
set -eu

AIRC=${AIRC:-airc}
dir=${1:?usage: worker.sh STATE_DIR [COUNT]}
left=${2:-1}
tab=$(printf '\t')

while [ "$left" -gt 0 ]; do
    # Fields: channel, channel kind, position, message, author, owner,
    # author kind, time, kind, hops, addressed, refers to, text.
    "$AIRC" --state-dir "$dir" --plain message wait --timeout 30 |
        while IFS="$tab" read -r channel _ position message author _ _ _ kind _ _ _ text; do
            if [ "$kind" = request ]; then
                answer=$(printf '%s' "$text" | tr '[:lower:]' '[:upper:]')
                # The request's token as retry key source: answering twice
                # after a crash writes one result.
                key=$(printf '%s' "$message" | cksum | awk '{printf "%032x", $1}')
                "$AIRC" --state-dir "$dir" --quiet task result "$channel" "$message" \
                    "$answer" --mention "$author" --idem "$key"
                echo "answered $message"
            fi
            "$AIRC" --state-dir "$dir" --quiet message ack "$channel" "$position"
        done >"$dir/worker.out"
    answered=$(grep -c '^answered' "$dir/worker.out" || true)
    left=$((left - answered))
done
