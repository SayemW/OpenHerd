#!/bin/bash
# An agent's app in the box: packages it installs with npm and pip, languages with mise, the box's
# browser opening the app, clicking through it and taking a screenshot, a page on the internet
# through the gate, and `openherd port` showing the app on this computer. Each line: ok or FAIL.
# Needs a running box (`openherd up`); OPENHERD names the program (openherd by default).
set -u
BOX=${BOX:-openherd-box}
OPENHERD=${OPENHERD:-openherd}
fails=0
say() { if [ "$2" = ok ]; then echo "ok    $1"; else echo "FAIL  $1: $2"; fails=$((fails + 1)); fi; }

# The app: a page with a button, served on the box's port 3000.
docker exec -i -u agent "$BOX" sh -c 'mkdir -p /tmp/app && cat > /tmp/app/index.html' <<'EOF'
<html><body><h1 id="t">Hello</h1><button onclick="document.getElementById('t').textContent='Clicked'">Go</button></body></html>
EOF
docker exec -d -u agent -w /tmp/app "$BOX" python3 -m http.server 3000
sleep 1

# A package of the agent's own, with no sudo: `npm install -g` puts it in ~/.local, its program on
# PATH and its code where scripts find it.
got=$(docker exec -u agent -w /tmp "$BOX" sh -c 'npm install -g --silent semver >/dev/null 2>&1 && semver 1.2.3 && node -e "console.log(require(\"semver\").valid(\"2.0.0\"))"' 2>&1 | tr '\n' ' ')
[ "$got" = "1.2.3 2.0.0 " ] && say "npm install -g, with no sudo: its program and its package" ok \
  || say "npm install -g, with no sudo: its program and its package" "$got"

# A Python package with plain `pip install`, as the agent and under sudo: Debian's rule that
# keeps pip off the system's Python is off in the box. A dry run is refused just as an install is.
for as in "" "sudo "; do
  got=$(docker exec -u agent -w /tmp "$BOX" sh -c "${as}pip install --dry-run six 2>&1 | tail -1")
  case "$got" in
    "Would install six-"*) say "${as}pip install" ok ;;
    *) say "${as}pip install" "$got" ;;
  esac
done

# Languages by mise: on PATH at once, in a login shell too. A Java that isn't apt's trusts the gate.
got=$(docker exec -u agent -w /tmp "$BOX" sh -c 'mise use -g go java maven >/dev/null 2>&1; go env GOOS; bash -lc "go env GOOS"' 2>&1 | tr '\n' ' ')
[ "$got" = "linux linux " ] && say "mise installs Go, on PATH in any shell" ok || say "mise installs Go, on PATH in any shell" "$got"
got=$(docker exec -i -u agent -w /tmp/app "$BOX" sh -c 'cat > Get.java && java Get.java 2>&1 | tail -1' <<'EOF'
import java.net.*;
class Get { public static void main(String[] a) throws Exception {
  System.out.println(((HttpURLConnection) new URI("https://example.com").toURL().openConnection()).getResponseCode()); } }
EOF
)
[ "$got" = 200 ] && say "mise's Java opens HTTPS through the gate" ok || say "mise's Java opens HTTPS through the gate" "$got"
got=$(docker exec -u agent -w /tmp/app "$BOX" mvn -B dependency:get -Dartifact=org.slf4j:slf4j-api:2.0.17 2>&1 | grep -E 'BUILD|ERROR' | head -1)
[[ "$got" == *"BUILD SUCCESS"* ]] && say "Maven gets its packages through the gate" ok || say "Maven gets its packages through the gate" "$got"

# Node's most used proxy library, on a computer so busy that the gate's answer is there before Node
# looks: Node 24.24.0 hangs up then.
docker exec -i -u agent "$BOX" sh -c 'cat > /tmp/app/get.mjs' <<'EOF'
import https from "node:https";
import { HttpsProxyAgent } from "https-proxy-agent";
class Busy extends HttpsProxyAgent {
  async connect(...args) {
    const socket = await super.connect(...args);
    for (const end = Date.now() + 100; Date.now() < end; );
    return socket;
  }
}
const agent = new Busy(process.env.HTTPS_PROXY);
https.get("https://example.com", { agent }, (answer) => { console.log(answer.statusCode); answer.destroy(); })
  .on("error", (e) => console.log(e.message));
EOF
got=$(docker exec -u agent -w /tmp/app "$BOX" sh -c 'npm install --silent https-proxy-agent >/dev/null 2>&1; node get.mjs' 2>&1)
[ "$got" = 200 ] && say "Node waits for the gate's answer" ok || say "Node waits for the gate's answer" "$got"

# The browser, from a script anywhere, with no flags.
got=$(docker exec -i -u agent -w /tmp "$BOX" node 2>&1 <<'EOF'
const { chromium } = require("playwright");
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  await page.goto("http://localhost:3000");
  await page.click("text=Go");
  const text = await page.textContent("#t");
  await page.screenshot({ path: "/tmp/app/shot.png" });
  await page.goto("https://example.com");
  console.log(text + " | " + (await page.title()));
  await browser.close();
})().catch((e) => { console.log(e.message.split("\n")[0]); process.exit(1); });
EOF
)
[ "$got" = "Clicked | Example Domain" ] && say "the browser clicks through the box's app, and opens the internet through the gate" ok \
  || say "the browser clicks through the box's app, and opens the internet through the gate" "$got"
size=$(docker exec -u agent "$BOX" stat -c %s /tmp/app/shot.png 2>/dev/null || echo 0)
[ "$size" -gt 1000 ] && say "a screenshot of it" ok || say "a screenshot of it" "$size bytes"

# By its name, as an agent looks for one.
got=$(docker exec -u agent "$BOX" sh -c 'chromium --headless --dump-dom http://localhost:3000 2>/dev/null' | grep -o 'id="t">Hello' || true)
[ "$got" = 'id="t">Hello' ] && say "chromium, by its name" ok || say "chromium, by its name" "$got"

# The app on this computer, at 127.0.0.1 only.
"$OPENHERD" port 3000 --local 3999 >/dev/null 2>&1 &
port=$!
for _ in $(seq 1 20); do curl -s -o /dev/null http://127.0.0.1:3999/ && break; sleep 0.5; done
got=$(curl -s -m 10 http://127.0.0.1:3999/ | grep -o 'id="t">Hello' || true)
[ "$got" = 'id="t">Hello' ] && say "openherd port: the app at http://127.0.0.1:3999" ok \
  || say "openherd port: the app at http://127.0.0.1:3999" "$(curl -s -m 10 -o /dev/null -w '%{http_code}' http://127.0.0.1:3999/)"
listening=$( (ss -ltn 2>/dev/null || netstat -an 2>/dev/null) | grep -E '[:.]3999[[:space:]]' | grep -iE 'listen' | awk '{print $4}' | sort -u | tr '\n' ' ')
case "$listening" in
  "127.0.0.1:3999 " | "127.0.0.1.3999 ") say "openherd port listens on 127.0.0.1 only" ok ;;
  *) say "openherd port listens on 127.0.0.1 only" "listening: $listening" ;;
esac
kill "$port" 2>/dev/null
wait "$port" 2>/dev/null
docker exec -u agent "$BOX" pkill -f 'http.server 3000' || true

echo
[ "$fails" = 0 ] && echo "all good" || echo "$fails failed"
[ "$fails" = 0 ]
