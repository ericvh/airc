set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }

export PATH="$PATH:/usr/local/bin:/opt/homebrew/bin:${HOME:-/nonexistent}/.docker/bin"
command -v docker >/dev/null || fail "Install Docker on the selected host."
if [ -n "${DOCKER_CONTEXT:-}" ] || [ -z "${DOCKER_HOST:-}" ]; then
    context=$(docker context show)
    socket=$(docker context inspect --format '{{.Endpoints.docker.Host}}' "$context")
else
    socket=$DOCKER_HOST
fi
case "$socket" in
    unix:///*) ;;
    *) fail "Choose a Docker engine on this host using its Unix socket." ;;
esac
unset DOCKER_CONTEXT DOCKER_HOST
engine() { docker --host "$socket" "$@"; }
[ "$(engine info --format '{{.OSType}}')" = linux ] ||
    fail "Start a Linux Docker engine on the selected host."

image_id=$(engine image inspect --format '{{.Id}}' "$image") ||
    fail "Build or load the selected mailbox image on this Docker engine first."
case "$image_id" in
    sha256:*) ;;
    *) fail "Docker did not return an image ID." ;;
esac

container="airc-mailbox-$name"
volume="$container"
label=io.airc.mailbox.managed
config=io.airc.mailbox.arguments
owner() {
    format='{{index .Labels "io.airc.mailbox.managed"}} {{.Driver}}{{if .Options}} custom{{end}}'
    engine volume inspect --format "$format" "$volume" 2>/dev/null
}

inspect() {
    format='{{.Id}}{{println}}{{.Image}}{{println}}{{index .Config.Labels "io.airc.mailbox.managed"}}{{println}}{{index .Config.Labels "io.airc.mailbox.arguments"}}{{println}}{{range .Mounts}}{{if eq .Destination "/var/lib/airc-mailbox"}}{{.Name}}{{end}}{{end}}'
    engine container inspect --format "$format" "$container" 2>/dev/null
}

existing=$(inspect || :)
if [ -z "$existing" ]; then
    if ! owner >/dev/null; then
        engine volume create --label "$label=1" "$volume" >/dev/null
    fi
    [ "$(owner)" = '1 local' ] || fail "That name belongs to an existing Docker volume. Choose another mailbox name."
    # A concurrent retry may create it first. Inspect either result before starting it.
    engine container create --pull never --name "$container" --restart unless-stopped \
        --network bridge --init --stop-timeout 30 --log-driver local \
        --user 65532:65532 --read-only --tmpfs /tmp:rw,noexec,nosuid,nodev,size=16m \
        --cap-drop ALL --security-opt no-new-privileges \
        --label "$label=1" --label "$config=$arguments" \
        --mount "type=volume,source=$volume,target=/var/lib/airc-mailbox" \
        "$image_id" "$@" >/dev/null || :
    existing=$(inspect) || fail "Docker did not create the mailbox container."
fi
id=$(printf '%s\n' "$existing" | sed -n '1p')
expected=$(printf '%s\n' "$id" "$image_id" 1 "$arguments" "$volume")
[ "$existing" = "$expected" ] && [ "$(owner)" = '1 local' ] ||
    fail "That container name already has a different setup. Choose another mailbox name."

if [ "$(engine container inspect --format '{{.State.Running}}' "$id")" != true ]; then
    engine container start "$id" >/dev/null
fi
for attempt in 1 2 3 4 5 6 7 8 9 10 11 12; do
    started=$(engine container inspect --format '{{if .State.Running}}{{.State.StartedAt}}{{end}}' "$id")
    if [ -n "$started" ]; then
        ready=$(engine container logs --tail 30 --since "$started" "$id" 2>/dev/null |
            head -c 24576 | grep -m 1 '^{"ok":true,"result":' || :)
        if [ -n "$ready" ]; then
            printf 'airc-mailbox-ready %s\n' "$ready"
            exit 0
        fi
    fi
    sleep 1
done
fail "The container did not report a ready mailbox. Check it with docker logs $container and retry."
