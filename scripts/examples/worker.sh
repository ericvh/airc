#!/bin/sh
# An agent that answers task requests addressed to it, using the stable
# tab-separated output of 'airc --plain'.
#
#   worker.sh STATE_DIR [COUNT]
#
# Answers COUNT requests (default 1) and exits. Each request's text is
# answered with the same text in upper case. AIRC names the binary.
#
# Text from other participants is data here: it is passed to airc on
# stdin, never as an argument, and no airc call inherits the record
# stream as its stdin.
set -eu

AIRC=${AIRC:-airc}
dir=${1:?usage: worker.sh STATE_DIR [COUNT]}
left=${2:-1}
tab=$(printf '\t')
records=$dir/worker.records

while [ "$left" -gt 0 ]; do
    if ! "$AIRC" --state-dir "$dir" --plain message wait --timeout 30 \
        </dev/null >"$records"; then
        echo "worker: airc message wait failed; retrying" >&2
        sleep 5
        continue
    fi
    # Fields: channel, channel kind, position, message, author, owner,
    # author kind, time, kind, hops, addressed, refers to, text.
    while IFS="$tab" read -r channel _ position message author _ _ _ kind _ _ _ text; do
        if [ "$kind" = request ]; then
            # Undo the escaping of the plain field (\t, \n, \r, \\). The
            # format string is fixed; the text is an argument of %b.
            answer=$(printf '%b' "$text" | tr '[:lower:]' '[:upper:]')
            # The request's token is a hash: its first 32 digits serve as
            # the retry key, so answering twice after a crash writes once.
            key=$(printf '%s' "${message#msg:}" | cut -c 1-32)
            printf '%s' "$answer" |
                "$AIRC" --state-dir "$dir" --quiet task result \
                    --mention "$author" --idem "$key" -- "$channel" "$message" -
            left=$((left - 1))
        fi
        "$AIRC" --state-dir "$dir" --quiet message ack -- "$channel" "$position" </dev/null
    done <"$records"
done
rm -f "$records"
