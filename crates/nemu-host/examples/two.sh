#!/bin/bash
# Runs the example `two` as two devices: two network namespaces that are joined by a cable, without
# root and without touching the real network.
# Usage: two.sh path/to/the/built/example new-data-folder firmware-folder snake|pair|file|tune [delay]
# With VPN=1 they are in a VPN instead, which carries no broadcasts.
# With a delay, each packet takes so many milliseconds: a round trip twice that.
set -e
[ "$1" = inside ] || exec unshare -rnm "$0" inside "$(realpath "$1")" "$(realpath -m "$2")" "$(realpath "$3")" "$4" "$5"
two=$2 data=$3 firmware=$4 game=$5 delay=$6
mkdir -p "$data"
unshare -n sleep 1000 & other=$!
trap 'kill $other' EXIT
until [ "$(readlink /proc/$other/ns/net)" != "$(readlink /proc/$$/ns/net)" ]; do sleep .05; done
if [ -n "$VPN" ]; then name=wg0 net=100.64.0 own=32 all=100.64.0.0/10; else name=eth0 net=10.9.0 own=24 all=10.9.0.0/24; fi
ip link add $name type veth peer name $name netns $other
join() { # number: this side of the network
    echo "ip link set lo up; ip addr add $net.$1/$own dev $name; ip link set $name up; ip route replace $all dev $name src $net.$1"
}
sh -c "$(join 1)"
nsenter -t $other -n sh -c "$(join 2)"
if [ -n "$delay" ]; then
    tc qdisc add dev $name root netem delay "${delay}ms"
    nsenter -t $other -n tc qdisc add dev $name root netem delay "${delay}ms"
fi
for inside in "" "nsenter -t $other -n"; do
    until $inside ip -br link show $name | grep -q " UP "; do sleep .1; done
done
"$two" "$data/host" "$firmware" "$game" host "$data/link" &
nsenter -t $other -n "$two" "$data/guest" "$firmware" "$game" guest "$data/link"
wait $!
