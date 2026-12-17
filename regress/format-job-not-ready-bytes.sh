#!/bin/sh

# The text of a #() job that has no output yet has the command as it is, also
# when the command has bytes that are not valid UTF-8 (the bytes \200 and
# \351). The status line draws it as tmux 3.8 does: a byte that is not a
# character is left out. (retmux made the text "<'%s-invalid-utf8' not
# ready>".)

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

# The jobs have the text "t$$" (the id of this script) in their command, so the
# script can wait for its own jobs, and only for them.
TAG=t$$

# wait_jobs: wait (at most 10 s) until no job of this script is left.
wait_jobs()
{
	n=0
	while pgrep -f "echo $TAG" >/dev/null; do
		n=$((n + 1))
		[ $n -le 100 ] || return 1
		sleep 0.1
	done
	return 0
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	wait_jobs
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 100 -y 5 cat || fail "new-session failed"
$TMUX set -g status-interval 1 || fail "set status-interval failed"
$TMUX2 new-session -d -s o -x 100 -y 5 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
$TMUX2 set -g status off || fail "outer set status failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# text: the status line (the last row of the outer pane) with no space at the
# start and the end.
text() { $TMUX2 capture-pane -p -t o | sed -n '5p' | sed -e 's/^ *//' -e 's/ *$//'; }

# check NAME WANT BYTES: the status format line has a job that sleeps 4 s and
# then prints the tag, a, BYTES and b, and the status line shows WANT while the
# job has no output (wait at most 4 s: the job has an output after that).
check()
{
	$TMUX set -g 'status-format[0]' "[#(sleep 4; echo ${TAG}a$3b)]" ||
		fail "$1: set status-format failed"
	want="[<'sleep 4; echo ${TAG}$2' not ready>]"
	n=0
	seen=
	while [ "$(text)" != "$want" ]; do
		case "$(text)" in *"not ready"*) seen=$(text) ;; esac
		n=$((n + 1))
		[ $n -le 40 ] || fail "$1: the status line is '$seen', want '$want'"
		sleep 0.1
	done
	wait_jobs || fail "$1: the job does not end"
}

check "ascii" "axb" "$(printf 'x')"
check "200" "ab" "$(printf '\200')"
check "351" "ab" "$(printf '\351')"

stop_server $TMUX2 || fail "the outer server does not stop"
stop_server $TMUX || fail "the server does not stop"
wait_jobs || fail "a job is left"
exit 0
