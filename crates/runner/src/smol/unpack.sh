# Puts the agents' files, which pack.sh wrote and it reads, in the place of what's in their home, as
# root. They're unpacked beside it first, and what was there goes only once all of them arrived.
set -e
name=.openherd-moving
home=/home/agent; new=$home/$name
# Their folders are on a disk of their own, where a file moves into its place at no cost.
work=$home/openherd; new_work=$work/$name
trap 'rm -rf $new $new_work' EXIT
rm -rf $new $new_work
mkdir $new $new_work
ln -s $new_work $new/openherd
tar -C $new --numeric-owner --keep-directory-symlink --ignore-zeros -xpSf -
rm $new/openherd
# Unlike `sync` alone, this fails when something couldn't be written.
sync -f $home $work
# What pack.sh sent last.
[ -f $new/$name ] || { echo "not all of the files arrived" >&2; exit 1; }
sent=$(cat $new/$name); rm $new/$name
got=$(find $new $new_work -type f -printf '%s\n' | awk '{n++; s += $1} END {printf "%.0f %.0f", n, s}')
[ "$got" = "$sent" ] || { echo "files and bytes sent: $sent; arrived: $got" >&2; exit 1; }
find $home -mindepth 1 -maxdepth 1 ! -path $work ! -path $new -exec rm -rf {} +
find $work -mindepth 1 -maxdepth 1 ! -path $new_work -exec rm -rf {} +
find $new -mindepth 1 -maxdepth 1 -exec mv -t $home {} +
find $new_work -mindepth 1 -maxdepth 1 -exec mv -t $work {} +
chown 1000:1000 $home $work
sync -f $home $work
