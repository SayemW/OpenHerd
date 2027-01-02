# Takes the agents' files out of a copy of smolvm's disk, /disk/agents.img, with no smolvm, for when
# its machine doesn't start, and puts them in $1, for pack.sh. A disk that wasn't shut down is
# repaired first. What couldn't be read is said in /disk/unread, and the rest goes on.
set -e
e2fsck -fy /disk/agents.img >&2 || [ $? -le 2 ]
mkdir /out
# It ends well even when it couldn't read a file: then it says more than its version.
debugfs -R 'rdump /home /work /out' /disk/agents.img >/said 2>&1
grep -v '^debugfs ' /said > /disk/unread || true
[ -d /out/home ] && [ -d /out/work ] || { cat /disk/unread >&2; exit 1; }
rm -rf /out/home/openherd
mv /out/work /out/home/openherd
# The owner of a link is left out: each is the agent's.
find /out/home -type l -exec chown -h 1000:1000 {} +
mv /out/home "$1"
