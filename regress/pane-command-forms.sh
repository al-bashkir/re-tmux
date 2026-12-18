#!/bin/sh

# What a pane stores of its command, its shell and its working directory, as in tmux 3.8:
# - one word runs as "SHELL -c WORD" ($0 is the name of the shell), more words run as they are;
# - no command starts a login shell ($0 is "-NAME");
# - a new pane takes default-shell as it is then, a respawned one keeps its old shell;
# - a respawn with no command runs the old words again, one with words replaces them;
# - a respawn with no -c keeps the old directory (pane_start_path), one with -c replaces it.
# The shells are links to /bin/sh with other names, so $0 shows what the shell was started as.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
HOME="$OUT"
export TMUX_TMPDIR HOME
TMUX="$TEST_TMUX -Ltest -f/dev/null"

cleanup()
{
	cd /
	$TMUX kill-server 2>/dev/null
	rm -rf "$OUT"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# A client that stops on a panic leaves a file in the directory where it runs.
cd "$OUT" || exit 1

# wait_file FILE TEXT: wait (at most 10 s) until the file has the line TEXT.
wait_file()
{
	n=0
	until [ "$(cat "$1" 2>/dev/null)" = "$2" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1 is '$(cat "$1" 2>/dev/null)', not '$2'"
		sleep 0.1
	done
}

mkdir "$OUT/d1" "$OUT/d2" || exit 1
ln -s /bin/sh "$OUT/shell1" || exit 1
ln -s /bin/sh "$OUT/shell2" || exit 1

SHELL=/bin/sh $TMUX new-session -d -s t -x 80 -y 24 'exec sleep 100' || fail "new-session failed"
$TMUX set -g default-shell "$OUT/shell1" || fail "set default-shell"
# A pane whose command has ended stays, so that it can be respawned and asked.
$TMUX set -g remain-on-exit on || fail "set remain-on-exit"

# One word: SHELL -c WORD.
$TMUX new-window -d -n a "echo \$0 >$OUT/a" || fail "new-window a"
wait_file "$OUT/a" shell1

# More words: run as they are (here $0 and $1 of the shell that is run).
$TMUX new-window -d -n b -- /bin/sh -c "echo \"\$0 \$1\" >$OUT/b" xx yy || fail "new-window b"
wait_file "$OUT/b" "xx yy"
case $($TMUX display-message -p -t b '#{pane_start_command}') in
*xx*yy*) ;;
*) fail "pane_start_command of b is '$($TMUX display-message -p -t b '#{pane_start_command}')'" ;;
esac

# No words: a login shell.
$TMUX new-window -d -n c || fail "new-window c"
[ -z "$($TMUX display-message -p -t c '#{pane_start_command}')" ] || fail "c has a command"
n=0
until $TMUX send-keys -t c "echo \$0 >$OUT/c" Enter && [ "$(cat "$OUT/c" 2>/dev/null)" = "-shell1" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "login shell: $OUT/c is '$(cat "$OUT/c" 2>/dev/null)'"
	sleep 0.2
done

# A new pane takes the shell that default-shell has now; a respawned one keeps its old shell,
# and runs the old words again.
$TMUX set -g default-shell "$OUT/shell2" || fail "set default-shell 2"
rm "$OUT/a"
$TMUX respawn-pane -k -t a || fail "respawn a"
wait_file "$OUT/a" shell1
$TMUX new-window -d -n e "echo \$0 >$OUT/e" || fail "new-window e"
wait_file "$OUT/e" shell2

# New words replace the old ones, and the next respawn uses the new ones.
$TMUX respawn-pane -k -t a "echo \$0 >$OUT/a2" || fail "respawn a with words"
wait_file "$OUT/a2" shell1
rm "$OUT/a2"
$TMUX respawn-pane -k -t a || fail "respawn a again"
wait_file "$OUT/a2" shell1

# The directory.
$TMUX new-window -d -n g -c "$OUT/d1" 'exec sleep 100' || fail "new-window g"
[ "$($TMUX display-message -p -t g '#{pane_start_path}')" = "$OUT/d1" ] || fail "g is not in d1"
$TMUX respawn-pane -k -t g || fail "respawn g"
[ "$($TMUX display-message -p -t g '#{pane_start_path}')" = "$OUT/d1" ] || fail "respawn lost d1"
$TMUX respawn-pane -k -t g -c "$OUT/d2" || fail "respawn g with -c"
[ "$($TMUX display-message -p -t g '#{pane_start_path}')" = "$OUT/d2" ] || fail "respawn kept d1"

stop_server $TMUX || fail "the server does not stop"
exit 0
