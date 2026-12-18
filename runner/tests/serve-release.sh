#!/bin/sh
# Serves a release on this computer, laid out as the real one (the GitHub release `runner`, where
# the site's /run/bin sends the installers): install.sh and install.ps1, and bin/ with each build
# as openherd-TARGET and their SHA256SUMS. The installers fetch from it with
# OPENHERD_RUN_SOURCE=http://127.0.0.1:PORT.
#
#   serve-release.sh DIR PORT ASSET=FILE...
#
# A FILE of - puts a stand-in there: for the box's build, where no box runs.
set -eu

dir=$1
port=$2
shift 2
runner=$(cd "$(dirname "$0")/.." && pwd)

mkdir -p "$dir/bin"
cp "$runner/install.sh" "$runner/install.ps1" "$dir/"
for pair in "$@"; do
    asset=${pair%%=*}
    file=${pair#*=}
    if [ "$file" = - ]; then
        printf 'a stand-in for %s\n' "$asset" >"$dir/bin/$asset"
    else
        cp "$file" "$dir/bin/$asset"
    fi
done
(
    cd "$dir/bin"
    if command -v sha256sum >/dev/null 2>&1; then sha256sum openherd-*; else shasum -a 256 openherd-*; fi >SHA256SUMS
    cat SHA256SUMS
)

nohup python3 -m http.server "$port" --bind 127.0.0.1 --directory "$dir" >"$dir.log" 2>&1 &
i=0
until curl -fs -o /dev/null "http://127.0.0.1:$port/install.sh"; do
    i=$((i + 1))
    [ "$i" -lt 30 ] || { cat "$dir.log"; exit 1; }
    sleep 1
done
echo "Serving $dir at http://127.0.0.1:$port"
