#!/bin/sh

# A client whose terminal (TERM) is not in the terminal database, or is in it
# but cannot be used, prints the error of tmux 3.8: a name that has no entry,
# an entry that cannot be read or is cut or is not an entry, and a generic
# entry (gn) give "missing or unsuitable terminal: NAME", and a hardcopy entry
# (hc) gives "can't use hardcopy terminal: NAME". The terminal database is a
# private directory (TERMINFO) that the script makes with tic.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

command -v tic >/dev/null 2>&1 || { echo "no tic, skipped"; exit 0; }

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# The entries: all names start with t, so they are in the directory t.
DB="$OUT/db"
mkdir "$DB" || exit 1
cat >"$OUT/entries" <<EOF
tt-gn|a generic terminal,
	gn, am, cols#80, lines#24, clear=\E[H\E[J,
tt-hc|a hardcopy terminal,
	hc, am, cols#80, lines#24, clear=\E[H\E[J,
tt-both|a generic hardcopy terminal,
	gn, hc, am, cols#80, lines#24, clear=\E[H\E[J,
tt-cut|an entry that is cut,
	am, cols#80, lines#24, clear=\E[H\E[J,
tt-noperm|an entry that cannot be read,
	am, cols#80, lines#24, clear=\E[H\E[J,
EOF
tic -o "$DB" "$OUT/entries" || fail "tic failed"
[ -f "$DB/t/tt-gn" ] || fail "tic did not make the entries in $DB/t"

# A cut entry and an entry that is not one.
head -c 20 "$DB/t/tt-cut" >"$OUT/cut" || fail "head failed"
cat "$OUT/cut" >"$DB/t/tt-cut" || fail "cut failed"
echo "this is not a terminal entry" >"$DB/t/tt-garbage" || fail "garbage failed"
: >"$DB/t/tt-empty" || fail "empty failed"

# A file that the user cannot read: root can read every file.
if [ "$(id -u)" != 0 ]; then
	chmod 000 "$DB/t/tt-noperm" || fail "chmod failed"
	noperm=1
else
	noperm=
fi

TERMINFO="$DB"
export TERMINFO

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX2 new-session -d -s o -x 80 -y 24 sleep 100 || fail "outer new-session failed"

# check NAME WANT: a client with the terminal NAME prints the error WANT (the
# whole line).
check()
{
	name=$1
	want=$2
	rm -f "$OUT/out" "$OUT/done"
	$TMUX2 new-window -d "env 'TERM=$name' $TMUX attach-session -t s >$OUT/out 2>&1; touch $OUT/done" ||
		fail "$name: outer window failed"
	n=0
	until [ -f "$OUT/done" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$name: the client did not end"
		sleep 0.1
	done
	got=$(cat "$OUT/out")
	[ "$got" = "$want" ] || fail "$name: got '$got', want '$want'"
}

check tt-none "missing or unsuitable terminal: tt-none"
check tt-garbage "missing or unsuitable terminal: tt-garbage"
check tt-empty "missing or unsuitable terminal: tt-empty"
check tt-cut "missing or unsuitable terminal: tt-cut"
[ -z "$noperm" ] || check tt-noperm "missing or unsuitable terminal: tt-noperm"
check tt-gn "missing or unsuitable terminal: tt-gn"
check tt-hc "can't use hardcopy terminal: tt-hc"
check tt-both "missing or unsuitable terminal: tt-both"

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX2 kill-server 2>/dev/null || true
stop_server $TMUX || fail "the server does not stop"
exit 0
