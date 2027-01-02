# What the tests against a real box share; `source` it. Each check prints PASS or FAIL. OPENHERD
# names the program (openherd by default), and only its own sandbox is ever tried: a computer may
# have another one, a person's, whose box has the same name. ON says what it runs on: docker or
# smolvm.
# shellcheck shell=bash
OPENHERD=${OPENHERD:-openherd}
pass=0; fail=0
x() { "$OPENHERD" shell bash -c "cd; $1" </dev/null 2>&1; }
ON=$(x '[ -S /run/gate.sock ] && echo smolvm || echo docker')
case $ON in
  docker|smolvm) echo "The sandbox of $(command -v "$OPENHERD"), on $ON" ;;
  *) echo "No sandbox of $OPENHERD runs here (openherd up starts one): $ON" >&2; exit 2 ;;
esac
check() {  # name, expected (regex), command in the box
  seen "$1" "$2" "$(x "$3")"
}
seen() {  # name, expected (regex), what was found
  if [[ "$3" =~ $2 ]]; then echo "PASS  $1"; pass=$((pass+1))
  else echo "FAIL  $1"; echo "      got: $(echo "$3" | head -c 300 | tr '\n' ' ')"; fail=$((fail+1)); fi
}
# Puts a file of this folder in the box's /tmp.
put() { x "base64 -d > /tmp/$1 <<<'$(base64 <"$(dirname "${BASH_SOURCE[0]}")/$1" | tr -d '\n')'"; }
