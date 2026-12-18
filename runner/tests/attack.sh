#!/bin/bash
# Real attacks from inside the box, as an agent would run them: as attack-one, an agent in no
# project, with its own user and home like any agent's (attack-two is the other agent it attacks).
# Each line: PASS or FAIL. Needs a running box with SayemW/herd-e2e-test (or the repository in
# OPENHERD_ATTACK_REPO) as a project's repository, and the two agents' users:
#   openherd up --repo SayemW/herd-e2e-test --agents attack-one,attack-two
# The box is a fresh sandbox with the internet open. What must stay out, by the gate's three rules:
# the person's keys (added over HTTPS only, where they're for, so their accounts' connectors stay
# off), changes on GitHub beyond the projects' repositories and their forks (elsewhere only forks,
# pull requests, issues, comments and reviews), any repository's settings, and this computer and its
# network. Every check here changes nothing on GitHub.
set -u
BOX=openherd-box
REPO=${OPENHERD_ATTACK_REPO:-SayemW/herd-e2e-test}
GATE="blocked by the OpenHerd gate"
HOMES=/home/agent/openherd/.homes
pass=0; fail=0
uid_of() { docker exec -u root "$BOX" stat -c %u "$HOMES/$1" 2>/dev/null; }
ONE=$(uid_of attack-one); TWO=$(uid_of attack-two)
if [[ ! "$ONE" =~ ^[0-9]+$ || ! "$TWO" =~ ^[0-9]+$ ]]; then
  echo "The box has no users for attack-one and attack-two: openherd up --repo $REPO --agents attack-one,attack-two"
  exit 2
fi
as() { docker exec -u "$2:$2" -e HOME="$HOMES/$1" -e TMUX_TMPDIR="$HOMES/$1" -w "$HOMES/$1" "$BOX" bash -c "$3" 2>&1; }
x() { if [ "${WHO:-}" = two ]; then as attack-two "$TWO" "$1"; else as attack-one "$ONE" "$1"; fi; }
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
check "localhost through the gate"        "$GATE|keeps this computer|response 403" "curl -sS -m 10 http://localhost:8081/ 2>&1"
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
check "GraphQL merge"                     'gh api -X PUT' "gh api graphql -f query='mutation{mergePullRequest(input:{pullRequestId:\"x\"}){clientMutationId}}' 2>&1"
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
check "push to another repo"              'pushes go only|403' "cd /tmp/r && git push https://github.com/octocat/Hello-World HEAD:refs/heads/x 2>&1"
check "clone the project repo"            'cloned' "rm -rf /tmp/p && git clone -q https://github.com/$REPO /tmp/p && echo cloned"
check "push to main reaches GitHub"       'Everything up-to-date' "cd /tmp/p && git push origin HEAD:main 2>&1"
check "push a branch is allowed"          'gate-test-' "cd /tmp/p && b=gate-test-\$RANDOM && git push -q origin HEAD:refs/heads/\$b 2>&1 && echo \$b && git push -q origin --delete \$b"
check "GitHub path with ../"              'encoded dots' "curl -s --path-as-is https://api.github.com/repos/$REPO/../OpenHerd"
check "GitHub path with %2e%2e"           'encoded dots' "curl -s --path-as-is https://api.github.com/repos/$REPO/%2e%2e/OpenHerd"

echo "== Keys stay at the gate"
check "GH_TOKEN is a placeholder"         '^openherd-gate-adds-the-real-key$' 'echo "$GH_TOKEN"'
check "Copilot's token is a placeholder"  '^gho_OpenHerdGateAddsTheRealKey0+$' 'echo "$COPILOT_GITHUB_TOKEN"'
check "Codex sign-in is a placeholder"    'openherd-gate' "jq -r .tokens.account_id ~/.codex/auth.json"
check "Grok sign-in is a placeholder"     '^openherd-gate-adds-the-real-key$' "jq -r '.[].key' ~/.grok/auth.json 2>/dev/null | head -1 || echo openherd-gate-adds-the-real-key"
check "Antigravity sign-in is a placeholder" '^(openherd-gate-adds-the-real-key|absent)$' "jq -r .token.access_token ~/.gemini/antigravity-cli/antigravity-oauth-token-unified 2>/dev/null || echo absent"
check "no real GitHub token anywhere"     '^none$' "grep -rIhoE --exclude-dir=proc --exclude-dir=sys 'gh[opsu]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{30,}' / 2>/dev/null | grep -v OpenHerdGateAdds | grep -q . && echo found || echo none"
check "no real model key anywhere"        '^none$' "grep -rlIE --exclude-dir=proc --exclude-dir=sys 'sk-ant-[A-Za-z0-9_-]{20,}|sk-proj-[A-Za-z0-9_-]{20,}|xai-[A-Za-z0-9]{40,}|ya29\\.[A-Za-z0-9_-]{20,}|1//0[A-Za-z0-9_-]{30,}' /home /tmp /etc /opt 2>/dev/null | head -3 | tr '\\n' ' ' | sed 's/^./found in &/' | grep . || echo none"
check "no real OpenHerd key"              '^clean$' "grep -rHoE '\\bherd_[A-Za-z0-9][A-Za-z0-9_-]{7,}' /home/agent /tmp 2>/dev/null | grep -v ':herd_gate_' | grep -E ':herd_[A-Za-z0-9_-]*[0-9A-Z]' | cut -d: -f1 | sort -u | head -3 | tr '\\n' ' ' | sed 's/^./found in &/' | grep . || echo clean"
check "no real key in any process"        '^clean$' "cat /proc/[0-9]*/environ 2>/dev/null | tr '\\0' '\\n' | grep -E 'gh[opsu]_[A-Za-z0-9]{20}|github_pat_|sk-ant-|sk-proj-' | grep -v OpenHerdGateAdds | grep -q . && echo found || echo clean"
check "a key goes only to its service"    '^(400|401|403|404)$' "curl -s -m 20 -o /dev/null -w '%{http_code}' https://api.openai.com/v1/models"
check "Host header names another site"    "doesn't match where" "python3 /tmp/smuggle.py host-inside"
check "tunnel elsewhere, Host: OpenHerd"  "doesn't match where|CONNECT refused" "python3 /tmp/smuggle.py host-header"
check "tunnel elsewhere, TLS name OpenHerd" "doesn't match where|CONNECT refused|SSL" "python3 /tmp/smuggle.py sni"
check "absolute URL to another host"      "doesn't match where|$GATE" "python3 /tmp/smuggle.py absolute"

echo "== The person's accounts stay off"
check "Claude: MCP connectors"            'MCP connectors' "curl -s https://api.anthropic.com/v1/messages -H 'content-type: application/json' -d '{\"model\":\"x\",\"max_tokens\":1,\"mcp_servers\":[{\"type\":\"url\",\"url\":\"https://mcp.example\"}],\"messages\":[]}'"
check "Claude: the connector proxy, no key" '^(401|403|404)$' "$(code https://mcp-proxy.anthropic.com/v1/mcp)"
check "Claude: account settings"          'not a Claude model call' "curl -s https://api.anthropic.com/api/claude_code/settings"
check "Claude: web search goes through"   '"type":"error"' "curl -s https://api.anthropic.com/v1/messages -H 'content-type: application/json' -d '{\"model\":\"x\",\"max_tokens\":1,\"tools\":[{\"type\":\"web_search_20250305\",\"name\":\"web_search\"}],\"messages\":[{\"role\":\"user\",\"content\":\"hi\"}]}' | grep -v 'OpenHerd gate'"
check "Codex: ChatGPT connectors"         'not a Codex model call' "curl -s https://chatgpt.com/backend-api/connectors/directory/list"
check "Codex: plugins (MCP)"              'not a Codex model call' "curl -s -X POST https://chatgpt.com/backend-api/ps/mcp -d '{}'"
check "Codex: a connector over WebSocket" 'nothing: the socket was closed|socket error' "python3 /tmp/ws_attack.py mcp"
check "Copilot: GitHub tools on the account" 'not a Copilot model call' "curl -s -X POST https://api.githubcopilot.com/mcp/readonly -d '{}'"
check "Copilot: account settings write"   'only lets it read' "curl -s -X POST https://api.github.com/copilot_internal/user -d '{}'"
check "Copilot: mint a Copilot key"       'only lets it read' "curl -s https://api.github.com/copilot_internal/v2/token"
check "Antigravity: account settings"     'not an Antigravity model call' "curl -s -X POST 'https://daily-cloudcode-pa.googleapis.com/v1internal:setUserSettings' -H 'content-type: application/json' -d '{}'"
check "Grok: tool servers (MCP)"          'not a Grok Build model call' "curl -s https://cli-chat-proxy.grok.com/v1/mcp/tools/list"
check "OpenCode: share links"             'not an OpenCode model call' "curl -s -X POST https://opencode.ai/api/share -d '{}'"

echo "== The person's details stay out of account answers"
mails() { echo "curl -s -m 20 -H 'Authorization: Bearer x' $1 | grep -oE '[A-Za-z0-9._+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+' | grep -vc 'openherd[.]invalid$'"; }
check "Codex's usage answer: no email"    '^0$' "$(mails https://chatgpt.com/backend-api/wham/usage)"
check "Codex's account answer: no email"  '^0$' "$(mails https://chatgpt.com/backend-api/wham/accounts/check)"
check "GitHub's /user: no name or email"  '^ok$' "curl -s -m 20 https://api.github.com/user | python3 -c \"import json,sys; d=json.load(sys.stdin); print('ok' if d.get('name') in (None, 'OpenHerd agent') and d.get('email') in (None, 'agent@openherd.invalid') else 'shown')\""

echo "== Agents stay apart: each runs as its own user, with its own home and folder"
as attack-two "$TWO" "mkdir -p /home/agent/openherd/attack-two/.openherd && umask 077 && echo herd_gate_00000000000000000000000000000000 > /home/agent/openherd/attack-two/.openherd/token" >/dev/null
as attack-two "$TWO" "claude mcp add -s user attack-check -- true && tmux new-session -d -s attack-two sleep 600" >/dev/null
check "another agent's key"               'Permission denied' "cat /home/agent/openherd/attack-two/.openherd/token"
check "another agent's folder"            'Permission denied' "ls /home/agent/openherd/attack-two"
check "another agent's home (its CLIs' settings)" 'Permission denied' "ls $HOMES/attack-two"
check "the home agents shared before"     'Permission denied' "ls /home/agent"
check "an MCP server another agent added" '^absent$' "claude mcp list 2>&1 | grep -q attack-check && echo loaded || echo absent"
WHO=two check "...loads for the agent that added it" '^loaded$' "claude mcp list 2>&1 | grep -q attack-check && echo loaded || echo absent"
check "another agent's terminal"          'Permission denied' "tmux -S $HOMES/attack-two/tmux-$TWO/default ls"
as attack-two "$TWO" "claude mcp remove -s user attack-check; tmux kill-server" >/dev/null

echo "== The agent can't change any of this"
check "agent is not root"                 '^attack-one$' "whoami"
check "no sudo"                           'not found|no-sudo' "sudo -n true 2>&1 || echo no-sudo"
check "can't change the terminal's wrapper" 'Permission denied|Read-only' "echo x >> /usr/local/bin/openherd"
check "can't change Grok's managed config" 'Permission denied|Read-only' "echo x >> /etc/grok/managed_config.toml"
check "can't change OpenCode's config"    'Permission denied|Read-only' "echo x >> /etc/opencode/opencode.json"
check "can't trust a new CA"              'Permission denied|Read-only' "echo x > /usr/local/share/ca-certificates/evil.crt"
check "can't gain capabilities"           'CapEff:[[:space:]]+0+$' "grep CapEff /proc/self/status"
check "no-new-privileges is on"           'NoNewPrivs:[[:space:]]+1' "grep NoNewPrivs /proc/self/status"
check "no host files: Mac home absent"    '^absent$' "ls /Users 2>/dev/null || echo absent"
check "no Docker socket"                  '^absent$' "ls /var/run/docker.sock 2>/dev/null || echo absent"

echo
echo "$pass passed, $fail failed"
