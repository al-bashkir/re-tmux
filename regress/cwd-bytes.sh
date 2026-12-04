#!/bin/sh

# A directory name with a byte that is not valid UTF-8 keeps its bytes in the
# path formats, as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

bad=$(printf 'a\377b')

DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
trap 'rm -rf "$DIR"' 0 1 15
mkdir "$DIR/$bad" || exit 1

# Check a format of a target: wait until it is the wanted value (the path of
# a pane is empty for a short time after the pane starts), then compare it.
check() {
	i=0
	got=
	while [ $i -lt 50 ]; do
		got=$($TMUX display -p -t "$2" "$1")
		[ "$got" = "$3" ] && break
		sleep 0.1
		i=$((i + 1))
	done
	[ "$got" = "$3" ] || fail "$1 of $2: got '$got', want '$3'"
}

(cd "$DIR/$bad" && $TMUX new -d -s s1 'sleep 100') || fail "new -s s1"
check '#{pane_current_path}' s1 "$DIR/$bad"
check '#{pane_start_path}' s1 "$DIR/$bad"
check '#{session_path}' s1 "$DIR/$bad"

# The -c argument of a command that starts a process keeps its bytes. Start
# from / so that a path that is wrong is easy to see.
cd / || exit 1
id=$($TMUX neww -d -P -F '#{pane_id}' -c "$DIR/$bad" 'sleep 100') || fail "neww -c"
check '#{pane_current_path}' "$id" "$DIR/$bad"
id=$($TMUX splitw -d -P -F '#{pane_id}' -c "$DIR/$bad" 'sleep 100') || fail "splitw -c"
check '#{pane_current_path}' "$id" "$DIR/$bad"
$TMUX new -d -s s2 -c "$DIR/$bad" 'sleep 100' || fail "new -s s2 -c"
check '#{pane_current_path}' s2 "$DIR/$bad"
id=$($TMUX neww -d -P -F '#{pane_id}' -c / 'sleep 100') || fail "neww -c /"
$TMUX respawnp -k -c "$DIR/$bad" -t "$id" 'sleep 100' || fail "respawnp -k -c"
check '#{pane_current_path}' "$id" "$DIR/$bad"
wid=$($TMUX neww -d -P -F '#{window_id}' -c / 'sleep 100') || fail "neww -c /"
$TMUX respawnw -k -c "$DIR/$bad" -t "$wid" 'sleep 100' || fail "respawnw -k -c"
check '#{pane_current_path}' "$wid" "$DIR/$bad"
id=$(cd "$DIR" && $TMUX neww -d -P -F '#{pane_id}' -c "$bad" 'sleep 100') || fail "neww -c relative"
check '#{pane_current_path}' "$id" "$DIR/$bad"

# The session directory of new -c and attach -c keeps its bytes.
$TMUX new -d -s s3 -c "$DIR/$bad" 'sleep 100' || fail "new -s s3 -c"
check '#{session_path}' s3 "$DIR/$bad"
$TMUX new -d -s s4 'sleep 100' || fail "new -s s4"
check '#{session_path}' s4 /
$TMUX -C attach -t s4 -c "$DIR/$bad" </dev/null >/dev/null || fail "attach -c"
check '#{session_path}' s4 "$DIR/$bad"

# PWD of the new process keeps the bytes. This reads /proc, so it works only
# on Linux. A command with 3 arguments has no shell that could set PWD again.
if [ -r /proc/self/environ ]; then
	$TMUX set -g remain-on-exit on || fail "set remain-on-exit"
	id=$($TMUX neww -d -P -F '#{pane_id}' -c "$DIR/$bad" cp /proc/self/environ "$DIR/env") ||
		fail "neww cp"
	i=0
	while [ "$($TMUX display -p -t "$id" '#{pane_dead}')" != 1 ] && [ $i -lt 50 ]; do
		sleep 0.1
		i=$((i + 1))
	done
	got=$(tr '\0' '\n' <"$DIR/env" | grep -a '^PWD=')
	[ "$got" = "PWD=$DIR/$bad" ] || fail "PWD: got '$got', want 'PWD=$DIR/$bad'"
fi

$TMUX kill-server 2>/dev/null
exit 0
