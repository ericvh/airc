set -eu
umask 077

fail() { printf '%s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || fail "Mailbox setup needs a Linux host with systemd user services."
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:$PATH"
command -v airc >/dev/null || fail "Install the airc command on this SSH host."
airc --no-input mailbox register --help >/dev/null 2>&1 ||
    fail "Update airc on this host to a build that supports sponsored mailboxes."
uid=$(id -u)
[ "$(loginctl show-user "$uid" --property=Linger --value 2>/dev/null)" = yes ] ||
    fail "Enable lingering for this SSH account with loginctl enable-linger so the mailbox can start at boot and stay running after logout."
if [ -z "${XDG_RUNTIME_DIR:-}" ] && [ -d "/run/user/$uid" ]; then
    export XDG_RUNTIME_DIR="/run/user/$uid"
fi
systemctl --user show-environment >/dev/null ||
    fail "This SSH account needs a running systemd user manager."

services=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
state="$HOME/.local/state/airc-mailboxes/$name"
unit="airc-mailbox-$name.service"
fragment=$(systemctl --user show "$unit" --property=FragmentPath --value 2>/dev/null || :)
[ -z "$fragment" ] || [ "$fragment" = "$services/$unit" ] ||
    fail "That service name already belongs to another systemd unit. Choose another name."
mkdir -p "$services" "$state"
[ ! -e "$state/keys.json" ] || fail "The mailbox directory already holds participant keys."

# Use exclusive links for installation so retries cannot replace an existing
# program or service definition. The sources are on the destinations' volumes.
run_tmp=$(mktemp "$state/setup.XXXXXX")
unit_tmp=
trap 'rm -f "$run_tmp"; if [ -n "$unit_tmp" ]; then rm -f "$unit_tmp"; fi' EXIT
unit_tmp=$(mktemp "$services/.airc-mailbox.XXXXXX")
{
    printf '%s\n' '#!/bin/sh' 'set -eu' 'umask 077' \
        'export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/usr/local/bin:$PATH"' \
        'dir=${0%/*}' 'exec 3>"$dir/ready.jsonl"' 'printf "%s\n" "$$" >&3'
    printf 'exec airc --state-dir "$dir" --json --no-input mailbox run %s >&3\n' "$arguments"
} > "$run_tmp"
chmod 700 "$run_tmp"

cat > "$unit_tmp" <<EOF
[Unit]
Description=AiRC mailbox $name

[Service]
Type=exec
ExecStart="%h/.local/state/airc-mailboxes/$name/run"
Restart=on-failure
RestartSec=2s
TimeoutStopSec=30s

[Install]
WantedBy=default.target
EOF

same_or_absent() { [ ! -L "$2" ] && { [ ! -e "$2" ] || cmp -s "$1" "$2"; }; }
install_once() { ln -T "$1" "$2" 2>/dev/null || { [ ! -L "$2" ] && cmp -s "$1" "$2"; }; }
same_or_absent "$run_tmp" "$state/run" &&
    same_or_absent "$unit_tmp" "$services/$unit" &&
    install_once "$run_tmp" "$state/run" &&
    install_once "$unit_tmp" "$services/$unit" ||
    fail "That service name is already in use with different settings. Choose another name."

systemctl --user daemon-reload
systemctl --user enable --now "$unit"

# Check the running process ID before using the startup result. An old
# ready file can remain across a stop, or while a restart is in progress.
for attempt in 1 2 3 4 5 6 7 8 9 10 11 12; do
    pid=$(systemctl --user show "$unit" --property=MainPID --value)
    if [ "$pid" != 0 ] && [ -s "$state/ready.jsonl" ]; then
        result=$(head -c 24576 "$state/ready.jsonl")
        if [ "$(printf '%s\n' "$result" | sed -n '1p')" = "$pid" ]; then
            ready=$(printf '%s\n' "$result" | sed -n '2p')
            if [ -n "$ready" ]; then
                printf 'airc-mailbox-ready %s\n' "$ready"
                exit 0
            fi
        fi
    fi
    sleep 1
done
fail "The service did not report a ready mailbox. Inspect it on the SSH host with journalctl --user -u $unit and try again."
