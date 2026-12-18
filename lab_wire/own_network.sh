#!/bin/bash
# A network of its own called `far`, behind this machine as behind a router.
set -e
echo "127.0.1.1 $(hostname)" >> /etc/hosts
mkdir -p /etc/netns/far
echo "nameserver 1.1.1.1" > /etc/netns/far/resolv.conf
ip netns add far
ip link add near type veth peer name far netns far
ip addr add 10.9.9.1/24 dev near
ip link set near up
ip -n far addr add 10.9.9.2/24 dev far
ip -n far link set lo up
ip -n far link set far up
ip -n far route add default via 10.9.9.1
sysctl -qw net.ipv4.ip_forward=1
iptables -t nat -A POSTROUTING -s 10.9.9.0/24 -j MASQUERADE
iptables -I FORWARD -i near -j ACCEPT
iptables -I FORWARD -o near -j ACCEPT
