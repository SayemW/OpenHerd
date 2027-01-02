# Makes the agents' box ready, as root in it, each time its machine starts: what Docker's own
# mounts do in a container. $1 is `new` the first time, when the disk is empty. Its input is the
# gate's certificate.
set -e
mkdir -p /gate-ca /data
cat > /gate-ca/gate.pem
# The disk of the agents' home and folders. One that wasn't shut down is repaired first.
disk=/dev/vdc
if [ "$1" = new ]; then
  mkfs.ext4 -q -F -L openherd "$disk"
else
  e2fsck -p "$disk" >/dev/null || [ $? -le 2 ]
fi
mount -o noatime,discard,noinit_itable "$disk" /data
[ -d /data/home ] || cp -a /home/agent /data/home
[ -d /data/work ] || install -d -o agent -g agent /data/work
mount --bind /data/home /home/agent
install -d -o agent -g agent /home/agent/openherd
mount --bind /data/work /home/agent/openherd
# The gate, by its name: the box's own way out (`openherd box way-out`) listens there.
grep -q openherd-gate /etc/hosts || echo "127.0.0.1 openherd-gate" >> /etc/hosts
exec /usr/local/bin/entrypoint.sh true
