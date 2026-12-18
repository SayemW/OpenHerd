# Gives agents their own users in the box, from a container of its own that holds the box's
# folders and nothing else (no network): the box itself can't change who owns a file.
# Arguments: +NAME:CLI for each agent to set up, =NAME for each other agent here.
# It says, a line each: uid NAME UID, moved NAME (from the user agents shared), cleaned NAME (an
# agent no longer here: its folder's key taken out), problem NAME WHAT.
set -eu
W=/home/agent/openherd
H=$W/.homes
OLD=/home/agent
SHARED=1000
say() { printf '%s\n' "$*"; }
# Reads as the user agents shared: what it could read is all a move can carry.
as_shared() { setpriv --reuid="$SHARED" --regid="$SHARED" --clear-groups -- "$@"; }

# The way in: each agent passes through to its own home and folder, and lists none.
if [ -L "$H" ]; then rm -f -- "$H"; fi
mkdir -p -- "$H"
chown root:root "$W" "$H"
chmod 0711 "$OLD" "$W" "$H"
# The home agents shared: its owner's alone now.
find "$OLD" -mindepth 1 -maxdepth 1 ! -name openherd ! -type l -exec chmod go-rwx {} +
# Anything among the homes that isn't an agent's own was put there by something else.
find "$H" -mindepth 1 -maxdepth 1 \( -type l -o ! -type d -o -uid -2000 \) -exec rm -rf -- {} +
exec 9<"$H"
flock 9
top=$(find "$H" -mindepth 1 -maxdepth 1 -type d -printf '%U\n' | sort -n | tail -n 1)
if [ -z "$top" ] || [ "$top" -lt 1999 ]; then top=1999; fi

# Moves agent $1 (CLI $2) to its own user ($3): its folder, and the conversation its CLI resumes.
move() {
  f=$W/$1
  h=$H/$1
  # A file linked from elsewhere would go with the folder: each is copied apart first.
  find "$f" -xdev -type f -links +1 -exec sh -c \
    'for x; do cp -p -- "$x" "$x.oh-copy" && mv -f -- "$x.oh-copy" "$x"; done' sh {} +
  chown -hR "$3:$3" "$f"
  case $2 in
  claude)
    p=$(printf %s "$f" | tr / -)
    if as_shared test -d "$OLD/.claude/projects/$p"; then
      mkdir -p "$h/.claude/projects"
      as_shared tar -C "$OLD/.claude/projects" -cf - -- "$p" |
        tar -C "$h/.claude/projects" -xf - --no-same-owner
    fi
    ;;
  codex)
    s=$OLD/.codex/sessions
    as_shared find "$s" -type f -name 'rollout-*.jsonl' 2>/dev/null | while IFS= read -r r; do
      as_shared head -n 1 -- "$r" | grep -qF "\"cwd\":\"$f\"" || continue
      d=$h/.codex/sessions/${r#"$s"/}
      mkdir -p "${d%/*}"
      as_shared cat -- "$r" >"$d"
    done
    ;;
  *)
    # Its CLI keeps its conversations among every agent's: it starts a new one.
    rm -f -- "$f/.openherd/started"
    ;;
  esac
  chown -hR "$3:$3" "$h"
}

keep=" "
for a; do
  case $a in
  =*) keep="$keep${a#=} " ;;
  +*) a=${a#+} && keep="$keep${a%%:*} " ;;
  esac
done

for a; do
  case $a in +*) ;; *) continue ;; esac
  a=${a#+}
  n=${a%%:*}
  cli=${a#*:}
  case $n in '' | -* | *[!a-z0-9-]*) say "problem $n name" && continue ;; esac
  h=$H/$n
  f=$W/$n
  if [ -d "$h" ]; then
    u=$(stat -c %u "$h")
  else
    top=$((top + 1))
    u=$top
    install -d -o "$u" -g "$u" -m 0700 -- "$h"
  fi
  if [ -L "$f" ] || { [ -e "$f" ] && [ ! -d "$f" ]; }; then say "problem $n folder" && continue; fi
  if [ ! -d "$f" ]; then
    install -d -o "$u" -g "$u" -m 0700 -- "$f"
  elif [ "$(stat -c %u "$f")" = "$SHARED" ]; then
    move "$n" "$cli" "$u"
    say "moved $n"
  elif [ "$(stat -c %u "$f")" != "$u" ]; then
    say "problem $n folder" && continue
  fi
  chmod 0700 "$h" "$f"
  say "uid $n $u"
done

# Folders of agents no longer here (they left, or their record is gone): still the shared
# user's, with no key in them. One that comes back gets its key again when it starts.
for f in "$W"/*; do
  n=${f##*/}
  if [ -L "$f" ] || [ ! -d "$f" ]; then continue; fi
  case $keep in *" $n "*) continue ;; esac
  if [ "$(stat -c %u "$f")" != "$SHARED" ]; then continue; fi
  t=$f/.openherd/token
  if [ -d "$f/.openherd" ] && [ ! -L "$f/.openherd" ] && { [ -e "$t" ] || [ -L "$t" ]; }; then
    rm -f -- "$t"
    say "cleaned $n"
  fi
  chmod 0700 "$f"
done
