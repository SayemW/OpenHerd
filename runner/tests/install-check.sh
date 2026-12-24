#!/bin/sh
# install.sh on this computer (a Mac, or Linux), as people run it: pasted into a terminal
# (curl … | sh), once for each SHELL given, each in a new home of its own. Then it checks what it
# installed: the builds the release holds for this computer and for its box, where updates come
# from, the PATH line in that shell's file, and openherd by name in a new terminal of that
# shell; that a second install changes nothing; that `sh -s -- ARGS` hands ARGS to openherd; and
# that `openherd uninstall` takes all of it away, with the shell's file as it was.
# That it waits while a new version is being published. That Docker gets to share an NVIDIA card,
# and one it can't share doesn't stop the install. And with no Docker, the installer says so and
# installs nothing.
#
#   install-check.sh SOURCE RELEASE THIS_BUILD BOX_BUILD SHELL...
#
# SOURCE is the release served (serve-release.sh) and RELEASE its folder here; THIS_BUILD and
# BOX_BUILD name the files in its bin/ the installer should pick. Docker is a stand-in: it runs,
# with nothing in it. A shell this computer doesn't have is skipped.
set -u

src=$1
release=$2
mine=$3
boxed=$4
shift 4
os=$(uname -s)
me=$(id -un)
work=$(mktemp -d)
failed=0

ok() { printf 'ok    %s\n' "$*"; }
bad() {
    printf 'FAIL  %s\n' "$*"
    failed=$((failed + 1))
}
# check WHAT COMMAND...: ok when COMMAND succeeds.
check() {
    what=$1
    shift
    if "$@"; then ok "$what"; else
        bad "$what"
        return 1
    fi
}
sum() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum <"$1"; else shasum -a 256 <"$1"; fi | cut -d ' ' -f 1
}
same() { [ -f "$1" ] && [ "$(sum "$1")" = "$(sum "$2")" ]; }
missing() { [ ! -e "$1" ]; }
said() { printf '%s\n' "$out" | sed 's/^/      | /'; }
# What the installer said: ended well, its last line LINE; mentions WORD.
ended_with() { [ "$status" = 0 ] && [ "$(printf '%s\n' "$out" | tail -n 1)" = "$1" ]; }
mentions() { printf '%s\n' "$out" | grep -qi "$1"; }
# Whether a file can be made in folder $1. Not `test -w`: busybox's (Alpine's) says yes to root
# even on a read-only mount, as the container jobs have the release.
writable() { (: >"$1/.writable") 2>/dev/null && rm -f "$1/.writable"; }

# Docker that runs, with nothing in it, ahead of any other on the PATH; and the PATH with no Docker.
mkdir -p "$work/docker"
cat >"$work/docker/docker" <<'EOF'
#!/bin/sh
case "$1 $2" in "info "* | *" ls") exit 0 ;; *) exit 1 ;; esac
EOF
chmod 755 "$work/docker/docker"
docker=$work/docker:$PATH
nodocker=$(printf '%s\n' "$PATH" | tr ':' '\n' | while IFS= read -r d; do
    if [ -n "$d" ] && [ ! -e "$d/docker" ]; then printf '%s:' "$d"; fi
done)
nodocker=${nodocker%:}

# A new terminal: the PATH it starts with, and how it starts each shell (a Mac's Terminal starts
# login shells; Linux's terminals start interactive ones, and sh reads ~/.profile only at login).
if [ "$os" = Darwin ]; then
    fresh=/usr/bin:/bin:/usr/sbin:/sbin
else
    fresh=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
fi
how() {
    case "$1:$os" in
        fish:*) echo -l ;;
        sh:* | dash:*) echo -l ;;
        *:Darwin) echo -il ;;
        *) echo -i ;;
    esac
}
# The file the installer puts its PATH line in, for a shell.
rc() {
    case "$1" in
        zsh) echo "$2/.zshrc" ;;
        bash) if [ "$os" = Darwin ]; then echo "$2/.bash_profile"; else echo "$2/.bashrc"; fi ;;
        fish) echo "$2/.config/fish/conf.d/openherd.fish" ;;
        *) echo "$2/.profile" ;;
    esac
}

# paste HOME SHELL PATH [ARGS]: pastes the installer's line into a terminal with this HOME,
# SHELL and PATH (ARGS after `sh -s --`). Sets out (what it said) and status.
paste() {
    h=$1 s=$2 p=$3
    shift 3
    out=$(cd "$h" && env HOME="$h" SHELL="$s" PATH="$p" OPENHERD_RUN_SOURCE="$src" \
        sh -c 'curl -fsSL "$OPENHERD_RUN_SOURCE/install.sh" | sh -s -- "$@"' sh "$@" 2>&1 </dev/null)
    status=$?
}

# terminal HOME SHELL COMMAND: runs COMMAND in a new terminal of SHELL. Sets out and status.
terminal() {
    out=$(cd "$1" && env -i HOME="$1" USER="$me" LOGNAME="$me" TERM=dumb PATH="$fresh" \
        "$2" "$(how "${2##*/}")" -c "$3" 2>&1 </dev/null)
    status=$?
}

installed() {  # HOME WHO
    runner=$1/.openherd/runner
    check "$2: this computer's build ($mine)" same "$runner/openherd" "$release/bin/$mine"
    check "$2: the box's build ($boxed)" same "$runner/openherd-box" "$release/bin/$boxed"
    check "$2: updates come from where it was installed from" [ "$(cat "$runner/source" 2>/dev/null)" = "$src" ]
    check "$2: openherd in ~/.local/bin" same "$1/.local/bin/openherd" "$runner/openherd"
    check "$2: nothing left of the download" missing "$runner"/.download.*
}

# uninstall HOME SHELL [ARGS]: runs openherd uninstall there. Sets out and status.
uninstall() {
    h=$1 s=$2
    shift 2
    out=$(cd "$h" && env HOME="$h" SHELL="$s" PATH="$docker" "$h/.local/bin/openherd" uninstall "$@" 2>&1 </dev/null)
    status=$?
}

for name in "$@"; do
    shell=$(command -v "$name") || {
        printf 'skip  %s: not on this computer\n' "$name"
        continue
    }
    h="$work/home-$name"
    mkdir -p "$h"
    echo "== SHELL=$shell"
    # The shell's file has the person's own line already; fish's is the installer's own.
    file=$(rc "$name" "$h")
    if [ "$name" != fish ]; then
        printf 'export MINE=1\n' >"$file"
        chmod 640 "$file"
    fi
    paste "$h" "$shell" "$docker"
    check "$name: the installer finished" [ "$status" = 0 ] || said
    installed "$h" "$name"
    check "$name: the PATH line is in ${file#"$h"/}" [ "$(grep -c '\.local/bin' "$file" 2>/dev/null)" = 1 ]
    terminal "$h" "$shell" 'openherd --version'
    check "$name: a new terminal runs openherd by name" [ "$status" = 0 ] || said

    paste "$h" "$shell" "$docker"
    check "$name: installing again (an update) finishes" [ "$status" = 0 ] || said
    check "$name, again: this computer's build" same "$h/.openherd/runner/openherd" "$release/bin/$mine"
    check "$name, again: the PATH line is there once" [ "$(grep -c '\.local/bin' "$file" 2>/dev/null)" = 1 ]

    version=$("$h/.openherd/runner/openherd" --version 2>&1)
    paste "$h" "$shell" "$docker" --version
    check "$name: sh -s -- ARGS runs openherd ARGS" ended_with "$version" || said

    uninstall "$h" "$shell"
    check "$name: uninstall with no one to ask removes nothing" [ "$status" = 1 ] || said
    installed "$h" "$name, still"
    uninstall "$h" "$shell" --yes
    check "$name: uninstall --yes finishes" ended_with "To install it again: curl -fsSL https://openherd.ai/run.sh | sh" || said
    check "$name: OpenHerd's folder is gone" missing "$h/.openherd"
    check "$name: ... and its link" [ ! -L "$h/.local/bin/openherd" ]
    if [ "$name" = fish ]; then
        check "$name: ... and its file" missing "$file"
    else
        # The empty line the installer put before its own stays.
        check "$name: its file has only the person's line" [ "$(cat "$file"; echo .)" = "$(printf 'export MINE=1\n\n.')" ]
        check "$name: ... with its permissions" [ "$(ls -l "$file" | cut -c 1-10)" = -rw-r----- ]
    fi
done

# A Mac with Apple's chip, in a shell under Rosetta (as Intel): it still gets the Apple build.
if [ "$os" = Darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] \
    && arch -x86_64 /usr/bin/true 2>/dev/null; then
    echo "== Under Rosetta"
    h="$work/home-rosetta"
    mkdir -p "$h"
    out=$(cd "$h" && env HOME="$h" SHELL=/bin/zsh PATH="$docker" OPENHERD_RUN_SOURCE="$src" \
        arch -x86_64 /bin/sh -c 'curl -fsSL "$OPENHERD_RUN_SOURCE/install.sh" | sh' 2>&1 </dev/null)
    check "rosetta: the installer finished" [ $? = 0 ] || said
    check "rosetta: this computer's build ($mine)" same "$h/.openherd/runner/openherd" "$release/bin/$mine"
fi

echo "== A new version being published"
# For a few minutes after a push to main, the release's files are being replaced one at a time:
# a build can be missing (404), then not match SHA256SUMS yet. The installer waits for the
# release to settle, then installs. Here this computer's build comes back after 5 s and the
# right SHA256SUMS after 20, so the installer meets each once (it tries every 15 s).
if writable "$release/bin"; then
    h="$work/home-publishing"
    mkdir -p "$h"
    sums="$release/bin/SHA256SUMS"
    cp "$sums" "$work/SHA256SUMS"
    mv "$release/bin/$mine" "$work/$mine"
    awk -v f="$mine" '$2 == f || $2 == "*" f { $1 = "0" } { print }' "$work/SHA256SUMS" >"$sums.new"
    mv "$sums.new" "$sums"
    (
        sleep 5
        mv "$work/$mine" "$release/bin/$mine"
        sleep 15
        cp "$work/SHA256SUMS" "$sums.new" && mv "$sums.new" "$sums"
    ) &
    paste "$h" /bin/sh "$docker"
    wait
    check "publishing: the installer waits for the release, then finishes" [ "$status" = 0 ] || said
    check "publishing: it says it's waiting, once" [ "$(printf '%s\n' "$out" | grep -c settle)" = 1 ] || said
    check "publishing: this computer's build" same "$h/.openherd/runner/openherd" "$release/bin/$mine"
else
    echo "skip  the release can't be changed here: $release"
fi

echo "== An NVIDIA card"
# The installer knows one by its device, which root in a container can make. NVIDIA's toolkit is a
# stand-in, and so is Docker, which lists the card once the toolkit has.
if [ "$os" = Linux ] && [ ! -e /dev/nvidiactl ] && mknod /dev/nvidiactl c 195 255 2>/dev/null; then
    mkdir -p "$work/shares" "$work/cannot"
    printf '#!/bin/sh\n[ ! -e "%s" ] || echo "  cdi: nvidia.com/gpu=all"\n' "$work/listed" >"$work/shares/docker"
    printf '#!/bin/sh\n[ "$1" = -v ] || exec "$@"\n' >"$work/shares/sudo"
    cp "$work/shares/docker" "$work/shares/sudo" "$work/cannot"
    printf '#!/bin/sh\ntouch "%s"\n' "$work/listed" >"$work/shares/nvidia-ctk"
    printf '#!/bin/sh\nexit 1\n' >"$work/cannot/nvidia-ctk"
    chmod 755 "$work/shares"/* "$work/cannot"/*
    h="$work/home-nvidia"
    mkdir -p "$h"
    paste "$h" /bin/sh "$work/cannot:$PATH"
    check "a card Docker can't share: the installer finishes" [ "$status" = 0 ] || said
    check "a card Docker can't share: it says so" mentions "go on without the card" || said
    check "a card Docker can't share: this computer's build" same "$h/.openherd/runner/openherd" "$release/bin/$mine"
    paste "$h" /bin/sh "$work/shares:$PATH"
    check "a card: Docker gets to share it" mentions "agents can use your graphics card" || said
    paste "$h" /bin/sh "$work/shares:$PATH"
    check "a card Docker shares already: nothing about it" [ "$(printf '%s\n' "$out" | grep -ci "graphics card")" = 0 ] || said
    rm -f /dev/nvidiactl
else
    echo "skip  no pretend card can be made here"
fi

echo "== No Docker"
if (PATH=$nodocker && command -v curl >/dev/null 2>&1); then
    h="$work/home-nodocker"
    mkdir -p "$h"
    paste "$h" /bin/sh "$nodocker"
    said
    check "no Docker: the installer stops, with an error" [ "$status" = 1 ]
    check "no Docker: it says Docker is what's missing" mentions docker
    check "no Docker: it installs nothing" missing "$h/.openherd/runner/openherd"
    check "no Docker: ... and changes no shell's file" missing "$h/.profile"
else
    echo "skip  Docker shares a folder with curl here: $(command -v docker)"
fi

rm -rf "$work"
echo "$failed failed"
[ "$failed" = 0 ]
