#!/bin/sh
# Trust the gatekeeper's certificate (it reads every request): in the system's store, in Java's
# form of it (`JAVA_TOOL_OPTIONS` names it), and in the agent's NSS store, which is the one Chromium
# reads. Then the box's main process runs as the agent.
set -e
if [ -f /gate-ca/gate.pem ]; then
  cp /gate-ca/gate.pem /usr/local/share/ca-certificates/openherd-gate.crt
  update-ca-certificates >/dev/null 2>&1
  trust extract --format=java-cacerts --purpose=server-auth --overwrite \
    /etc/ssl/java-cacerts || true
  setpriv --reuid=agent --regid=agent --init-groups env HOME=/home/agent sh -c '
    db=sql:$HOME/.pki/nssdb
    mkdir -p "$HOME/.pki/nssdb"
    [ -f "$HOME/.pki/nssdb/cert9.db" ] || certutil -d "$db" -N --empty-password
    certutil -d "$db" -D -n openherd-gate 2>/dev/null || true
    certutil -d "$db" -A -t C,, -n openherd-gate -i /gate-ca/gate.pem' || true
fi
exec setpriv --reuid=agent --regid=agent --init-groups --inh-caps=-all --bounding-set=-all env HOME=/home/agent "$@"
