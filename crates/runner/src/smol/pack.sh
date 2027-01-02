# Writes the agents' files, from their home in $1, to its output as a tar archive, as root. Once all
# of them were read, a second archive follows, with a file that says how many there are and the bytes
# in them: unpack.sh goes by that. (tar fills up what it can't read with zeros, and goes on.)
set -e
cd "$1"
name=.openherd-moving # where unpack.sh works: one that's here is left from a move that was cut off
find . \( -path ./$name -o -path ./openherd/$name \) -prune -o -type f -printf '%s\n' |
  awk '{n++; s += $1} END {printf "%.0f %.0f", n, s}' > /tmp/$name
tar --numeric-owner --anchored --exclude=./$name --exclude=./openherd/$name -cSf - .
tar -C /tmp -cf - $name
