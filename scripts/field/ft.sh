#!/usr/bin/env bash
# Field topology for ADR 0078 checks on one Linux host.
# Each peer sits on its own internal network behind a NAT router; the
# routers and a dedicated iroh relay share an internal "wan" network with
# no route to the internet. Every object is named $AIRC_FIELD_NAME-*
# (default airc-ft) on the subnets 10.$AIRC_FIELD_NET.* (default 231), so
# two topologies can run side by side.
#   ft.sh up | down | loss PERCENT | peer NAME CMD... | cli NAME ARGS...
set -euo pipefail
IMAGE=${AIRC_FIELD_IMAGE:-airc-fieldtest:local}
NAME=${AIRC_FIELD_NAME:-airc-ft}
SUBNET=${AIRC_FIELD_NET:-231}
RELAY_IMAGE=n0computer/iroh-relay@sha256:2afcc01c0176e61667f31e9f7e9f4bee6b9255132001e5f267ec2d78e409b8a8
PEERS=(alice bob charlie)
declare -A NET=([alice]=1 [bob]=2 [charlie]=3)
RELAY_IP=10.$SUBNET.0.10
RELAY="http://${RELAY_IP}:3340"

wan_if() { # interface of the router on the wan network
  docker exec "$NAME-r-$1" sh -c "ip -o -4 addr show | awk '/10\\.$SUBNET\\.0\\./{print \$2}'"
}

up() {
  docker network create --internal --subnet 10.$SUBNET.0.0/24 $NAME-wan >/dev/null
  docker run -d --name $NAME-relay --network $NAME-wan --ip "$RELAY_IP" \
    --read-only --cap-drop ALL --security-opt no-new-privileges "$RELAY_IMAGE" --dev >/dev/null
  for p in "${PEERS[@]}"; do
    n=${NET[$p]}
    docker network create --internal --subnet "10.$SUBNET.$n.0/24" "$NAME-lan-$p" >/dev/null
    docker run -d --name "$NAME-r-$p" --network $NAME-wan --ip "10.$SUBNET.0.$((n + 1))" \
      --cap-add NET_ADMIN --sysctl net.ipv4.ip_forward=1 "$IMAGE" >/dev/null
    docker network connect --ip "10.$SUBNET.$n.2" "$NAME-lan-$p" "$NAME-r-$p"
    docker exec "$NAME-r-$p" iptables -t nat -A POSTROUTING -o "$(wan_if "$p")" -j MASQUERADE
    docker run -d --name "$NAME-$p" --network "$NAME-lan-$p" --ip "10.$SUBNET.$n.10" \
      --cap-add NET_ADMIN --shm-size 256m "$IMAGE" >/dev/null
    docker exec "$NAME-$p" sh -c "ip route replace default via 10.$SUBNET.$n.2"
    docker exec "$NAME-$p" airc --state-dir /state --json init --suite hybrid >/dev/null
    docker exec -d "$NAME-$p" sh -c "airc --state-dir /state daemon run --relay $RELAY >/state/daemon.log 2>&1"
  done
  for p in "${PEERS[@]}"; do
    for _ in $(seq 60); do
      docker exec "$NAME-$p" grep -q "daemon running for" /state/daemon.log 2>/dev/null && break
      sleep 1
    done
  done
}

down() {
  for p in "${PEERS[@]}"; do docker rm -f "$NAME-$p" "$NAME-r-$p" >/dev/null 2>&1 || true; done
  docker rm -f $NAME-relay >/dev/null 2>&1 || true
  for p in "${PEERS[@]}"; do docker network rm "$NAME-lan-$p" >/dev/null 2>&1 || true; done
  docker network rm $NAME-wan >/dev/null 2>&1 || true
}

# Loss on each router's wan interface, both directions (egress netem on the
# wan side and on the lan side).
loss() {
  for p in "${PEERS[@]}"; do
    for dev in "$(wan_if "$p")" "$(docker exec "$NAME-r-$p" sh -c "ip -o -4 addr show | awk '/10\\.$SUBNET\\.${NET[$p]}\\./{print \$2}'")"; do
      if [ "$1" = 0 ]; then
        docker exec "$NAME-r-$p" tc qdisc del dev "$dev" root 2>/dev/null || true
      else
        docker exec "$NAME-r-$p" tc qdisc replace dev "$dev" root netem loss "$1%"
      fi
    done
  done
}

case "${1:-}" in
  up) up ;;
  down) down ;;
  loss) loss "$2" ;;
  peer) p=$2; shift 2; docker exec "$NAME-$p" "$@" ;;
  cli) p=$2; shift 2; docker exec -i "$NAME-$p" airc --state-dir /state --json "$@" ;;
  *) echo "usage: ft.sh up|down|loss PERCENT|peer NAME CMD...|cli NAME ARGS..." >&2; exit 2 ;;
esac
