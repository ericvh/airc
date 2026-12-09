#!/bin/sh
# Helper sandbox for Linux bubblewrap. A launcher runs
#
#   bwrap.sh WORK COMMAND [ARGUMENT...]
#
# with the command's stdin and stdout connected to `airc mcp --helper`, which
# runs outside the sandbox and holds the bound connection. WORK is the only
# directory the helper process may write.
#
# The helper process gets new user, PID, network, IPC, UTS, and cgroup
# namespaces, no capabilities, a read-only view of the system directories, a
# private /tmp, and WORK. The daemon's state directory, the user's home
# directory, and the daemon's socket are not mounted, and no other process is
# visible.
set -eu
work=$1
shift
exec bwrap \
    --unshare-all --die-with-parent --new-session --cap-drop ALL \
    --ro-bind /usr /usr \
    --ro-bind-try /bin /bin --ro-bind-try /sbin /sbin \
    --ro-bind-try /lib /lib --ro-bind-try /lib64 /lib64 \
    --ro-bind-try /etc/alternatives /etc/alternatives \
    --ro-bind-try /etc/ld.so.cache /etc/ld.so.cache \
    --proc /proc --dev /dev --tmpfs /tmp \
    --bind "$work" "$work" --chdir "$work" \
    --clearenv --setenv PATH /usr/local/bin:/usr/bin:/bin --setenv TMPDIR "$work" \
    -- "$@"
