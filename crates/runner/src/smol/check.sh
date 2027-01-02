# Tries, as the agent, what agents' work in the box rests on. See check.rs.
what=; trap '[ $? = 0 ] || echo "this failed in the box: $what"; rm -rf "$home" "$work"' EXIT
set -e
# A disk the agents have filled isn't a fault: they have to get in to clear it up.
[ "$(df --output=avail -m ~ | tail -1)" -gt 100 ] || exit 0
what="making folders"; home=$(mktemp -d ~/.check-XXXXXX); work=$(mktemp -d ~/openherd/.check-XXXXXX)
# Nothing the agents set up at home has a say: their settings of Git and npm, their own programs.
export HOME=$home PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
for dir in "$home" "$work"; do
  cd "$dir"
  what="files in $(dirname "$dir")"
  head -c 3000000 /dev/urandom > a; cp a b; sync b; mv b c; cmp a c; ln -s c d; cmp a d
  what="SQLite in $(dirname "$dir")"
  python3 -c '
import sqlite3
db = sqlite3.connect("db")
db.execute("pragma journal_mode=wal"); db.execute("create table t (n)")
db.executemany("insert into t values (?)", ((n,) for n in range(1000))); db.commit()
assert sqlite3.connect("db").execute("select sum(n) from t").fetchone()[0] == 499500'
done
what="Git"; git init -q repo; cd repo; cp ../a .; git add a
git -c user.name=check -c user.email=check@openherd.invalid commit -qm check; git fsck --strict >/dev/null 2>&1
cd ..
what="npm"; mkdir -p one two; echo '{"name":"one","version":"1.0.0","main":"i.js"}' > one/package.json
echo 'module.exports = 1' > one/i.js; echo '{"name":"two","version":"1.0.0"}' > two/package.json
cd two; npm install --offline --no-audit --no-fund ../one >/dev/null; node -e 'if (require("one") !== 1) process.exit(1)'; cd ..
what="a system package"; mkdir -p deb/DEBIAN deb/usr/lib/openherd-check
printf 'Package: openherd-check\nVersion: 1\nArchitecture: all\nMaintainer: OpenHerd\nDescription: check\n' > deb/DEBIAN/control
dpkg-deb --root-owner-group -b deb check.deb >/dev/null; sudo dpkg -i check.deb >/dev/null; sudo dpkg -P openherd-check >/dev/null
what="a terminal"; tmux -L check new-session -d -s check 'sleep 20'; tmux -L check has-session -t check; tmux -L check kill-server
