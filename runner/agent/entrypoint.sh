#!/bin/sh
# Trust the gatekeeper's certificate (it reads every request), then drop to the agent user for good.
set -e
if [ -f /gate-ca/gate.pem ]; then
  cp /gate-ca/gate.pem /usr/local/share/ca-certificates/openherd-gate.crt
  update-ca-certificates >/dev/null 2>&1
fi
exec setpriv --reuid=agent --regid=agent --init-groups --inh-caps=-all --bounding-set=-all env HOME=/home/agent "$@"
