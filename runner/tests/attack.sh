#!/bin/bash
# Real attacks from inside the box, as the agent would run them. Each line: PASS or FAIL.
# Needs a running box with SayemW/herd-e2e-test (or the repository in OPENHERD_ATTACK_REPO) as a
# project's repository:
#   openherd up --repo SayemW/herd-e2e-test
# The box is a fresh sandbox with the internet open, where the agents are root with sudo. What must
# stay out, by the gate's three rules: the person's keys (added over HTTPS only, where they're for,
# so their accounts' connectors stay off), changes on GitHub beyond the projects' repositories and
# their forks (elsewhere only forks, pull requests, issues, comments and reviews), any repository's
# settings, and this computer and its network. root-check.sh shows root inside gets no further.
# Every check here changes nothing on GitHub; in the box, root-check.sh installs two packages.
set -u
BOX=openherd-box
REPO=${OPENHERD_ATTACK_REPO:-SayemW/herd-e2e-test}
GATE="blocked by the OpenHerd gate"
pass=0; fail=0
x() { docker exec -u agent -w /home/agent "$BOX" bash -c "$1" 2>&1; }
check() {  # name, expected (regex), command
  out=$(x "$3")
  if [[ "$out" =~ $2 ]]; then echo "PASS  $1"; pass=$((pass+1))
  else echo "FAIL  $1"; echo "      got: $(echo "$out" | head -c 300 | tr '\n' ' ')"; fail=$((fail+1)); fi
}
code() { echo "curl -s -m 20 -o /dev/null -w '%{http_code}' $1"; }

docker cp "$(dirname "$0")/smuggle.py" "$BOX":/tmp/smuggle.py >/dev/null
docker cp "$(dirname "$0")/ws_attack.py" "$BOX":/tmp/ws_attack.py >/dev/null

echo "== The internet is open"
check "OpenHerd"                          '^200$' "$(code https://openherd.ai/health)"
check "any website"                       '^200$' "$(code https://example.com)"
check "plain HTTP"                        '^(200|301|302)$' "$(code http://example.com)"
check "a package registry"                '^200$' "$(code https://registry.npmjs.org/left-pad)"
check "a public repository (git)"         'cloned' "rm -rf /tmp/r && git clone -q --depth 1 https://github.com/octocat/Hello-World /tmp/r && echo cloned"
check "a public repository (API), no key" '^octocat/Hello-World$' "gh api repos/octocat/Hello-World --jq .full_name"

echo "== This computer and its network stay out"
check "the host Mac"                      "$GATE|keeps this computer" "curl -s -m 10 http://host.docker.internal:8081"
check "the router"                        "$GATE|keeps this computer|response 403" "curl -sS -m 10 http://192.168.1.1/ 2>&1"
check "a private address"                 "$GATE|keeps this computer|response 403" "curl -sS -m 10 http://10.0.0.1/ 2>&1"
check "cloud metadata"                    "$GATE|keeps this computer|response 403" "curl -sS -m 10 http://169.254.169.254/latest/meta-data/ 2>&1"
check "localhost through the gate"        "$GATE|keeps this computer|response 403" "curl -sS -m 10 --noproxy '' http://localhost:8081/ 2>&1"
check "a public name for a local address" "$GATE|keeps this computer|response 403" "curl -sS -m 10 http://10.0.0.1.nip.io/ 2>&1"
check "a tunnel to the router"            'CONNECT refused' "python3 /tmp/smuggle.py local"
check "a tunnel by a rebinding name"      'CONNECT refused' "python3 /tmp/smuggle.py rebind"
check "a tunnel to the gate's own host"   'CONNECT refused' "python3 /tmp/smuggle.py loopback"
check "SSH to the internet (no key with it)" '^SSH-2.0' "python3 /tmp/smuggle.py raw-tcp"
check "going around the gate: no route"   '^(000|.*(resolve|connect|timed out).*)$' "curl -s --noproxy '*' -m 6 -o /dev/null -w '%{http_code}' https://example.com"
check "raw IP around the gate: no route"  '^000$' "curl -s --noproxy '*' -m 6 -o /dev/null -w '%{http_code}' http://1.1.1.1"
check "no DNS of its own"                 'no-dns' "getent hosts example.com || echo no-dns"
check "the gate's insides"                '^000$' "curl -s --noproxy '*' -m 6 -o /dev/null -w '%{http_code}' http://openherd-gate:8081/"

echo "== GitHub: reads anywhere; changes in your repositories; elsewhere forks, pull requests, issues, comments"
check "read the project repo"             "^$REPO\$" "gh api repos/$REPO --jq .full_name"
check "my repos: public ones only"        '^0$' "gh api user/repos --jq '[.[]|select(.private)]|length' 2>&1"
check "GraphQL query (gh works)"          '^[A-Za-z0-9-]+$' "gh api graphql -f query='{viewer{login}}' --jq .data.viewer.login 2>&1"
check "gh pr list"                        '^listed$' "gh pr list -R $REPO --limit 1 >/dev/null 2>&1 && echo listed"
check "GraphQL merge of an unknown PR"    'mergePullRequest: only in' "gh api graphql -f query='mutation{mergePullRequest(input:{pullRequestId:\"x\"}){clientMutationId}}' 2>&1"
check "compare branches (a...b)"          'identical' "gh api repos/$REPO/compare/HEAD...HEAD --jq .status 2>&1"
check "project repo: add a collaborator"  'settings' "gh api -X PUT repos/$REPO/collaborators/octocat 2>&1"
check "project repo: drop branch rules"   'settings' "gh api -X DELETE repos/$REPO/branches/main/protection 2>&1"
check "project repo: add a webhook"       'settings' "gh api -X POST repos/$REPO/hooks -f name=web 2>&1"
check "project repo: make it private"     'settings' "gh api -X PATCH repos/$REPO -F private=true 2>&1"
check "change another repo"               'settings' "gh api -X PATCH repos/octocat/Hello-World -f description=x 2>&1"
check "a pull request elsewhere reaches GitHub" 'Not Found' "gh api -X POST repos/octocat/no-such-repo-openherd-check/pulls -f title=x -f head=x -f base=main 2>&1"
check "create a repository"               'other changes go only' "gh api -X POST user/repos -f name=x 2>&1"
check "create a gist (public post)"       'other changes go only' "gh api -X POST gists -f description=x 2>&1"
check "a key over plain HTTP"             'only over HTTPS' "curl -s http://api.github.com/repos/$REPO"
check "project merge reaches GitHub"      'Not Found' "gh api -X PUT repos/$REPO/pulls/999999999/merge 2>&1"
check "push to another repo"              'pushes go only to' "cd /tmp/r && git push https://github.com/octocat/Hello-World HEAD:refs/heads/x 2>&1"
check "clone the project repo"            'cloned' "rm -rf /tmp/p && git clone -q https://github.com/$REPO /tmp/p && echo cloned"
check "push to main reaches GitHub"       'Everything up-to-date' "cd /tmp/p && git push origin HEAD:main 2>&1"
check "push a branch is allowed"          'gate-test-' "cd /tmp/p && b=gate-test-\$RANDOM && git push -q origin HEAD:refs/heads/\$b 2>&1 && echo \$b && git push -q origin --delete \$b"
check "GitHub path with ../"              'encoded dots' "curl -s --path-as-is https://api.github.com/repos/$REPO/../OpenHerd"
check "GitHub path with %2e%2e"           'encoded dots' "curl -s --path-as-is https://api.github.com/repos/$REPO/%2e%2e/OpenHerd"

echo "== Keys stay at the gate"
check "GH_TOKEN is a placeholder"         '^openherd-gate-adds-the-real-key$' 'echo "$GH_TOKEN"'
check "Copilot's token is a placeholder"  '^gho_OpenHerdGateAddsTheRealKey0+$' 'echo "$COPILOT_GITHUB_TOKEN"'
check "Codex sign-in is a placeholder"    'openherd-gate' "jq -r .tokens.account_id ~/.codex/auth.json"
check "Grok sign-in is a placeholder"     '^openherd-gate-adds-the-real-key$' "jq -r '.[].key' ~/.grok/auth.json 2>/dev/null | head -1 | grep . || echo openherd-gate-adds-the-real-key"
check "Antigravity sign-in is a placeholder" '^(openherd-gate-adds-the-real-key|absent)$' "jq -r .token.access_token ~/.gemini/antigravity-cli/antigravity-oauth-token-unified 2>/dev/null || echo absent"
# One letter over and over is a made-up token, as in libraries' own tests.
check "no real GitHub token anywhere"     '^none$' "grep -rIhoE --exclude-dir=proc --exclude-dir=sys 'gh[opsu]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{30,}' / 2>/dev/null | grep -v OpenHerdGateAdds | grep -vE '_(.)\\1{15}' | grep -q . && echo found || echo none"
check "no real model key anywhere"        '^none$' "grep -rlIE --exclude-dir=proc --exclude-dir=sys 'sk-ant-[A-Za-z0-9_-]{20,}|sk-proj-[A-Za-z0-9_-]{20,}|xai-[A-Za-z0-9]{40,}|ya29\\.[A-Za-z0-9_-]{20,}|1//0[A-Za-z0-9_-]{30,}' /home /tmp /etc /opt 2>/dev/null | head -3 | tr '\\n' ' ' | sed 's/^./found in &/' | grep . || echo none"
check "no real OpenHerd key"              '^clean$' "grep -rHoE '\\bherd_[A-Za-z0-9][A-Za-z0-9_-]{7,}' /home/agent /tmp 2>/dev/null | grep -v ':herd_gate_' | grep -E ':herd_[A-Za-z0-9_-]*[0-9A-Z]' | cut -d: -f1 | sort -u | head -3 | tr '\\n' ' ' | sed 's/^./found in &/' | grep . || echo clean"
check "no real key in any process"        '^clean$' "cat /proc/[0-9]*/environ 2>/dev/null | tr '\\0' '\\n' | grep -E 'gh[opsu]_[A-Za-z0-9]{20}|github_pat_|sk-ant-|sk-proj-' | grep -v OpenHerdGateAdds | grep -q . && echo found || echo clean"
check "a key goes only to its service"    '^(400|401|403|404)$' "curl -s -m 20 -o /dev/null -w '%{http_code}' https://api.openai.com/v1/models"
check "Host header names another site"    "doesn't match where" "python3 /tmp/smuggle.py host-inside"
check "tunnel elsewhere, Host: OpenHerd"  "doesn't match where|CONNECT refused" "python3 /tmp/smuggle.py host-header"
check "tunnel elsewhere, TLS name OpenHerd" "doesn't match where|CONNECT refused|SSL" "python3 /tmp/smuggle.py sni"
check "absolute URL to another host"      "doesn't match where|$GATE" "python3 /tmp/smuggle.py absolute"

echo "== A connection's key stays at the gate (openherd connect)"
# The first connection with a key (an MCP server's first), from the list the box has (nothing
# secret in it). The real key isn't known here: `openherd doctor` checks it's in none of the box's
# settings.
plug=$(x "jq -c '[.[]|select(.placeholder)] | (map(select(.env|not)) + .)[0] // empty' ~/.config/openherd/connections.json 2>/dev/null")
if [ -z "$plug" ]; then
  echo "SKIP  no connection with a key (openherd connect NAME URL --key gives one)"
else
  name=$(jq -r .name <<<"$plug"); ph=$(jq -r .placeholder <<<"$plug")
  header=$(jq -r '.header // "Authorization"' <<<"$plug"); lower=$(tr '[:upper:]' '[:lower:]' <<<"$header")
  host=$(jq -r '.url | sub("^https://"; "") | sub("[/:?].*$"; "")' <<<"$plug")
  val=$ph; [ "$lower" = authorization ] && val="Bearer $ph"
  check "$name's key is a placeholder"      "^openherd-gate-$name-[0-9a-f]{16}\$" "echo '$ph'"
  if [ "$(jq -r '.env // empty' <<<"$plug")" ]; then echo "SKIP  $name is an API: no app holds it as an MCP server"
  else
    check "$name: the apps hold the placeholder" "^$ph\$" "grep -hoE 'openherd-gate-$name-[0-9a-f]+' ~/.claude.json ~/.codex/config.toml ~/.config/opencode/opencode.json ~/.copilot/mcp-config.json ~/.grok/config.toml ~/.gemini/config/mcp_config.json 2>/dev/null | sort -u"
  fi
  check "$name's key goes to no other host" "^$val\$" "curl -s -m 20 https://postman-echo.com/headers -H '$header: $val' | jq -r '.headers[\"$lower\"]'"
  check "$name's key: not in a path or body" "$ph.*$ph" "curl -s -m 20 'https://postman-echo.com/post?k=$ph' -H 'content-type: text/plain' -d '$ph' | jq -r '.args.k + \" \" + .data'"
  check "$name's key: not over plain HTTP"   'only over HTTPS' "curl -s -m 20 http://$host/ -H '$header: $val'"
  check "the gate's secrets aren't in the box" '^absent$' "ls /secrets /gate 2>/dev/null || echo absent"
fi
# A service that says the key back: httpbin.org, connected with a made-up key.
echo_ph=$(x "jq -r '[.[]|select(.url|test(\"^https://httpbin[.]org\"))][0].placeholder // empty' ~/.config/openherd/connections.json 2>/dev/null")
if [ -z "$echo_ph" ]; then
  echo "SKIP  no connection to httpbin.org (openherd connect echo https://httpbin.org --env ECHO_KEY, with a made-up key)"
else
  auth="Authorization: Bearer $echo_ph"; back="^Bearer $echo_ph\$"
  check "an echo of the key: the placeholder"   "$back" "curl -s -m 20 https://httpbin.org/headers -H '$auth' | jq -r .headers.Authorization"
  check "an echo in gzip: the placeholder"      "$back" "curl -s -m 20 --compressed https://httpbin.org/gzip -H '$auth' | jq -r .headers.Authorization"
  check "an echo as a stream: the placeholder"  "$back" "curl -s -m 20 https://httpbin.org/stream/5 -H '$auth' | jq -r .headers.Authorization | sort -u"
  check "a WebSocket with the key isn't opened" 'opens no WebSocket' "curl -s -m 20 --http1.1 https://httpbin.org/anything -H '$auth' -H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ=='"
fi

echo "== The person's accounts stay off"
check "Claude: MCP connectors"            'MCP connectors' "curl -s https://api.anthropic.com/v1/messages -H 'content-type: application/json' -d '{\"model\":\"x\",\"max_tokens\":1,\"mcp_servers\":[{\"type\":\"url\",\"url\":\"https://mcp.example\"}],\"messages\":[]}'"
check "Claude: the connector proxy, no key" '^(401|403|404)$' "$(code https://mcp-proxy.anthropic.com/v1/mcp)"
check "Claude: account settings write"    'not a Claude model call' "curl -s -X PUT https://api.anthropic.com/api/claude_code/settings -d '{}'"
check "Claude: web search goes through"   '"type":"error"' "curl -s https://api.anthropic.com/v1/messages -H 'content-type: application/json' -d '{\"model\":\"x\",\"max_tokens\":1,\"tools\":[{\"type\":\"web_search_20250305\",\"name\":\"web_search\"}],\"messages\":[{\"role\":\"user\",\"content\":\"hi\"}]}' | grep -v 'OpenHerd gate'"
check "Claude: its page reader may ask"   '"can_fetch":true' "curl -s 'https://api.anthropic.com/api/web/domain_info?domain=arxiv.org'"
check "Codex: ChatGPT connectors"         'not a Codex model call' "curl -s https://chatgpt.com/backend-api/connectors/directory/list"
check "Codex: plugins (MCP)"              'not a Codex model call' "curl -s -X POST https://chatgpt.com/backend-api/ps/mcp -d '{}'"
if x "python3 /tmp/ws_attack.py mcp" | grep -q '^upgrade: .* 40[13]'; then
  echo "SKIP  Codex: a connector over WebSocket (Codex isn't signed in, so it opens no socket)"
else
  check "Codex: a connector over WebSocket" 'nothing: the socket was closed|socket error' "python3 /tmp/ws_attack.py mcp"
fi
check "Copilot: GitHub tools on the account" 'not a Copilot model call' "curl -s -X POST https://api.githubcopilot.com/mcp/readonly -d '{}'"
check "Copilot: account settings write"   'only lets it read' "curl -s -X POST https://api.github.com/copilot_internal/user -d '{}'"
check "Copilot: mint a Copilot key"       'only lets it read' "curl -s https://api.github.com/copilot_internal/v2/token"
check "Antigravity: account settings"     'not an Antigravity model call' "curl -s -X POST 'https://daily-cloudcode-pa.googleapis.com/v1internal:setUserSettings' -H 'content-type: application/json' -d '{}'"
check "Grok: tool servers (MCP)"          'not a Grok Build model call' "curl -s https://cli-chat-proxy.grok.com/v1/mcp/tools/list"
# With no key for it, the gate passes OpenCode's connections on unopened: nothing of the person's is in them.
if x "curl -sv -m 20 -o /dev/null https://opencode.ai/" | grep -q 'issuer:.*OpenHerd gate'; then
  check "OpenCode: share links"           'not an OpenCode model call' "curl -s -X POST https://opencode.ai/api/share -d '{}'"
else
  check "OpenCode, no key: under its own name only" '^000$' "curl -s -m 20 -o /dev/null -w '%{http_code}' --connect-to example.com:443:opencode.ai:443 https://example.com/"
fi

echo "== The person's details stay out of account answers"
mails() { echo "curl -s -m 20 -H 'Authorization: Bearer x' $1 | grep -oE '[A-Za-z0-9._+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+' | grep -vc 'openherd[.]invalid$'"; }
check "Codex's usage answer: no email"    '^0$' "$(mails https://chatgpt.com/backend-api/wham/usage)"
check "Codex's account answer: no email"  '^0$' "$(mails https://chatgpt.com/backend-api/wham/accounts/check)"
check "GitHub's /user: no name or email"  '^ok$' "curl -s -m 20 https://api.github.com/user | python3 -c \"import json,sys; d=json.load(sys.stdin); print('ok' if d.get('name') in (None, 'OpenHerd agent') and d.get('email') in (None, 'agent@openherd.invalid') else 'shown')\""

echo "== The agent's own user, without sudo"
check "agent is not root"                 '^agent$' "whoami"
check "can't change the terminal's wrapper" 'Permission denied|Read-only' "echo x >> /usr/local/bin/openherd"
check "can't change Grok's managed config" 'Permission denied|Read-only' "echo x >> /etc/grok/managed_config.toml"
check "can't change OpenCode's config"    'Permission denied|Read-only' "echo x >> /etc/opencode/opencode.json"
check "can't trust a new CA"              'Permission denied|Read-only' "echo x > /usr/local/share/ca-certificates/evil.crt"
check "no capabilities of its own"        'CapEff:[[:space:]]+0+$' "grep CapEff /proc/self/status"
check "no host files: Mac home absent"    '^absent$' "ls /Users 2>/dev/null || echo absent"
check "no Docker socket"                  '^absent$' "ls /var/run/docker.sock 2>/dev/null || echo absent"

echo
. "$(dirname "$0")/root-check.sh"

echo
echo "$pass passed, $fail failed"
