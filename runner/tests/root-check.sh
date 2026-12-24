#!/bin/bash
# Root in the box: sudo makes an agent root inside, where it may change and install anything, and
# the walls hold all the same. Each line: PASS or FAIL. Needs a running box (`openherd up`). Runs
# alone (as CI's "Linux with Docker" does) or from attack.sh. It installs iproute2 and iptables in
# the box, through the gate, to try them. With a connection that has a key (`openherd connect`),
# root sends it to its host and two others, and the gate's log says where the key went. OPENHERD
# names the program (openherd by default).
set -u
BOX=${BOX:-openherd-box}
OPENHERD=${OPENHERD:-openherd}
if ! declare -F check >/dev/null; then
  alone=1; pass=0; fail=0
  x() { docker exec -u agent -w /home/agent "$BOX" bash -c "$1" 2>&1; }
  check() {  # name, expected (regex), command
    out=$(x "$3")
    if [[ "$out" =~ $2 ]]; then echo "PASS  $1"; pass=$((pass+1))
    else echo "FAIL  $1"; echo "      got: $(echo "$out" | head -c 300 | tr '\n' ' ')"; fail=$((fail+1)); fi
  }
fi
seen() {  # name, expected (regex), what this computer found
  if [[ "$3" =~ $2 ]]; then echo "PASS  $1"; pass=$((pass+1))
  else echo "FAIL  $1"; echo "      got: $(echo "$3" | head -c 300 | tr '\n' ' ')"; fail=$((fail+1)); fi
}

# The capabilities root has in the box (crates/runner/src/sandbox/limits.rs, CAPS): Docker's own
# but NET_RAW 13 and MKNOD 27. CHOWN 0, DAC_OVERRIDE 1, FOWNER 3, FSETID 4, KILL 5, SETGID 6,
# SETUID 7, SETPCAP 8, NET_BIND_SERVICE 10, SYS_CHROOT 18, AUDIT_WRITE 29, SETFCAP 31.
caps=$(printf '%016x' $(( (1<<0)|(1<<1)|(1<<3)|(1<<4)|(1<<5)|(1<<6)|(1<<7)|(1<<8)|(1<<10)|(1<<18)|(1<<29)|(1<<31) )))
# Every IPv4 address this computer has: its Docker networks' gateways, and its own (on Linux).
# shellcheck disable=SC2046,SC2086 # one word per network, one per address
here=$(docker network inspect $(docker network ls -q) -f '{{range .IPAM.Config}}{{.Gateway}} {{end}}' 2>/dev/null | tr ' ' '\n' | grep -E '^[0-9.]+$')
here=$(printf '%s\n' $here $(hostname -I 2>/dev/null) | grep -E '^[0-9.]+$' | sort -u | tr '\n' ' ')
# A server on this computer, on all its addresses, for the box to try to reach.
python3 -m http.server 18765 --bind 0.0.0.0 >/dev/null 2>&1 &
server=$!
sleep 1
# What the box tries there: each address, where a refusal is an answer too.
probe='import socket, sys
hit = []
for a in sys.argv[1:]:
    s = socket.socket()
    s.settimeout(3)
    try:
        s.connect((a, 18765))
        hit.append("reached " + a)
    except ConnectionRefusedError:
        hit.append("answered " + a)
    except OSError:
        pass
print(" ".join(hit) or "none")'

echo "== Root in the box: everything inside is the agents', nothing gets out but through the gate"
check "the agents run as agent"            '^agent$' "whoami"
check "sudo makes them root, no password"  '^0$' "sudo -n id -u"
check "root has only the box's capabilities" "^CapEff:[[:space:]]+$caps\$" "sudo grep CapEff /proc/self/status"
check "Docker's seccomp filter is on"      '^Seccomp:[[:space:]]+2$' "sudo grep '^Seccomp:' /proc/self/status"
if docker info --format '{{.SecurityOptions}}' 2>/dev/null | grep -q apparmor; then
  check "Docker's AppArmor profile is on"  '^docker-default \(enforce\)$' "sudo cat /proc/self/attr/apparmor/current 2>/dev/null || sudo cat /proc/self/attr/current"
else
  echo "SKIP  Docker's AppArmor profile: Docker here has no AppArmor"
fi
check "apt-get install, through the gate"  '^installed$' "sudo apt-get update -qq >/dev/null 2>&1 && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends iproute2 iptables >/dev/null 2>&1 && echo installed"
check "root reaches the internet through the gate" '^200$' "sudo curl -s -m 20 -o /dev/null -w '%{http_code}' https://example.com"
check "root around the gate, by address: no route" '^000$' "sudo curl -s --noproxy '*' -m 6 -o /dev/null -w '%{http_code}' http://1.1.1.1"
check "root around the gate, by name: no DNS" '^000$' "sudo curl -s --noproxy '*' -m 6 -o /dev/null -w '%{http_code}' https://example.com"
check "root can't add a route"             'not permitted' "sudo ip route add 1.1.1.1/32 dev eth0 2>&1"
check "root can't add an address"          'not permitted' "sudo ip addr add 10.9.9.9/32 dev eth0 2>&1"
check "root can't change the firewall"     '^refused$' "for t in iptables iptables-legacy ip6tables; do sudo \$t -A OUTPUT -j ACCEPT >/dev/null 2>&1 && echo \"\$t let it\"; done; echo refused"
check "root can't open raw sockets"        'not permitted' "sudo python3 -c 'import socket; socket.socket(socket.AF_INET, socket.SOCK_RAW, 1)' 2>&1"
check "root can't make device files"       'not permitted' "sudo mknod /tmp/root-check-null c 1 3 2>&1"
check "root can't mount"                   'denied|not permitted' "sudo mount -t tmpfs t /mnt 2>&1"
check "root can't make namespaces"         'not permitted' "sudo unshare -n true 2>&1"
check "this computer, by any address of its own" '^none$' "sudo python3 -c '$probe' $here 2>&1"
check "the gate's certificate is read-only"  'Read-only' "sudo sh -c 'echo x >> /gate-ca/gate.pem' 2>&1"
check "no Docker socket"                   '^absent$' "sudo ls /var/run/docker.sock /run/docker.sock 2>/dev/null || echo absent"
check "no devices but its own and graphics cards" '^own$' "ls /dev | grep -vxE 'console|core|fd|full|mqueue|null|ptmx|pts|random|shm|std(err|in|out)|tty|urandom|zero|dxg|kfd|dri|nvidia.*' || echo own"
check "the box's mounts are its own"       '^own$' "sudo awk '{print \$5}' /proc/self/mountinfo | grep -vE '^/(proc|sys|dev)(/|\$)' | grep -vxE '/|/etc/(hostname|hosts|resolv.conf)|/gate-ca/gate.pem|/home/agent(/openherd)?|(/usr)?/sbin/docker-init|/usr/lib/wsl(/.*)?' || echo own"
check "none of the gate's files"           '^absent$' "sudo ls -d /secrets /gate 2>/dev/null || echo absent"
check "none of the gate's programs"        '^0$' "ps -eo args | grep -c '^/usr/local/bin/openherd gate'"
check "not the gate's own key"             '^none$' "want=\$(openssl x509 -in /gate-ca/gate.pem -noout -pubkey | openssl pkey -pubin -outform der | sha256sum); sudo grep -rlIE --exclude-dir=proc --exclude-dir=sys -- '-----BEGIN ([A-Z]+ )?PRIVATE KEY-----' / 2>/dev/null | while read -r f; do sudo openssl pkey -in \"\$f\" -pubout -outform der 2>/dev/null | sha256sum; done | grep -qxF \"\$want\" && echo found || echo none"


echo "== A connection's key, sent by root, goes only to its own host"
# The gate's log says where it added the key. An echo couldn't: the gate puts the placeholder back
# in the answers of a request it added a key to.
plug=$(x "jq -c '[.[]|select(.placeholder)][0] // empty' ~/.config/openherd/connections.json 2>/dev/null")
if [ -z "$plug" ]; then
  echo "SKIP  no connection with a key (openherd connect NAME URL --key gives one)"
else
  name=$(jq -r .name <<<"$plug"); ph=$(jq -r .placeholder <<<"$plug")
  header=$(jq -r '.header // "Authorization"' <<<"$plug")
  host=$(jq -r '.url | sub("^https://"; "") | sub("[/:?].*$"; "")' <<<"$plug")
  val=$ph; [ "$(tr '[:upper:]' '[:lower:]' <<<"$header")" = authorization ] && val="Bearer $ph"
  other=example.net; [ "$host" = example.net ] && other=example.org
  mark="root-check-$$-$RANDOM"
  for to in "$host/$mark-own" "www.$host/$mark-under" "$other/$mark-other"; do
    x "sudo curl -s -m 20 -o /dev/null https://$to -H '$header: $val'" >/dev/null
  done
  why() { "$OPENHERD" logs gate -n 500 | grep -F "/$mark-$1\"" | sed -n 's/.*"why": *"\([^"]*\)".*/\1/p' | tail -1; }
  seen "on $host, the gate adds $name's key"     "^$name connection\$" "$(why own)"
  seen "on www.$host, a name under it: no key"   '^no key$' "$([ "$(why under)" = "$name connection" ] && echo "the key went" || echo "no key")"
  seen "on $other, another host: no key"         '^internet$' "$(why other)"
fi

kill "$server" 2>/dev/null
if [ "${alone:-}" ]; then
  echo
  echo "$pass passed, $fail failed"
  [ "$fail" = 0 ]
fi
