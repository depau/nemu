#!/bin/bash
# Runs the example `range` on devices of their own: network namespaces on one bridge, without
# root and without touching the real network. Usage: range.sh path/to/the/built/example
set -e
[ "$1" = inside ] || exec unshare -rnm "$0" inside "$(realpath "$1")"
range=$2
dir=$(mktemp -d); trap 'kill $(jobs -p) 2>/dev/null; rm -rf "$dir"' EXIT
ip link add name lan0 type bridge; ip link set lan0 up

device() { # name address: a namespace on the bridge
    unshare -n sleep 1000 & local pid=$!; pids[$1]=$pid
    until [ "$(readlink /proc/$pid/ns/net)" != "$(readlink /proc/$$/ns/net)" ]; do sleep .05; done
    ip link add name "v$1" type veth peer name eth netns $pid
    ip link set "v$1" master lan0 up
    nsenter -t $pid -n sh -c "ip link set lo up; ip addr add $2/24 dev eth; ip link set eth up"
}
start() { # namespace name arguments
    local pid=${pids[$1]} name=$2; shift 2
    nsenter -t "$pid" -n "$range" "$dir/key" "$name" "$@" &
}
declare -A pids
device a 10.9.0.1; device b 10.9.0.2; device c 10.9.0.3
echo "== a and b in one network, b with two phones"
start a a 10.9.0.1/24; start b b1 10.9.0.2/24; start b b2 10.9.0.2/24; sleep 4
echo "== c hears no broadcasts, and knows only the address of a"
nsenter -t "${pids[c]}" -n sh -c 'ip addr del 10.9.0.3/24 dev eth; ip addr add 10.9.0.3/25 dev eth'
start c c 10.9.0.3/25 @10.9.0.1; sleep 8
echo "== b is cut off"; ip link set vb down; sleep 17
echo "== and back"; ip link set vb up; sleep 8
