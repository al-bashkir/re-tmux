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

# Check a format of a target: wait until it is not empty (pane_current_path
# is empty for a short time after the pane starts), then compare it.
check() {
	i=0
	got=
	while [ $i -lt 50 ]; do
		got=$($TMUX display -p -t "$2" "$1")
		[ -n "$got" ] && break
		sleep 0.1
		i=$((i + 1))
	done
	[ "$got" = "$3" ] || fail "$1 of $2: got '$got', want '$3'"
}

(cd "$DIR/$bad" && $TMUX new -d -s s1 'sleep 100') || fail "new -s s1"
check '#{pane_current_path}' s1 "$DIR/$bad"
check '#{pane_start_path}' s1 "$DIR/$bad"
check '#{session_path}' s1 "$DIR/$bad"

$TMUX kill-server 2>/dev/null
exit 0
