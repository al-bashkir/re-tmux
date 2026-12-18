#!/bin/sh

# The directory in TMUX_TMPDIR keeps its bytes, also when they are not valid
# UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: the server has its socket in a
# directory of that directory (the name of the directory of the socket is
# tmux-UID in tmux 3.8, so only the part before it is compared), and the error
# for a directory that cannot be used names the directory with its bytes.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
uid=$(id -u)

fail()
{
	echo "$*" >&2
	[ -z "$TMUX" ] || $TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	[ -z "$TMUX" ] || $TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

hex() { od -An -v -tx1 | tr -d ' \n'; }

for byte in '\200' '\351'; do
	bad=$(printf "t${byte}y")
	mkdir "$OUT/$bad" || fail "mkdir"
	TMUX_TMPDIR="$OUT/$bad"
	export TMUX_TMPDIR
	TMUX="$TEST_TMUX -f/dev/null -Ltmpdir-bytes"

	# The socket is in the directory.
	$TMUX new-session -d -s u cat || fail "$byte: new-session failed"
	got=$($TMUX display-message -p '[#{socket_path}]' | hex)
	first=$(printf '[%s/' "$OUT/$bad" | hex)
	last=$(printf '/tmpdir-bytes]\n' | hex)
	case "$got" in
	"$first"*"$last") ;;
	*) fail "$byte: socket_path: got '$got', want '$first'...'$last'" ;;
	esac
	n=$(ls "$OUT/$bad"/*/tmpdir-bytes 2>/dev/null | wc -l)
	[ "$n" -eq 1 ] || fail "$byte: the socket is not in the directory"
	stop_server $TMUX || fail "$byte: the server does not stop"
	rm -f "$OUT/$bad"/*/tmpdir-bytes

	# The same for a label that has the byte.
	label=$(printf "l${byte}")
	TMUX="$TEST_TMUX -f/dev/null -L$label"
	$TMUX new-session -d -s u cat || fail "$byte: label: new-session failed"
	got=$($TMUX display-message -p '[#{socket_path}]' | hex)
	last=$(printf '/%s]\n' "$label" | hex)
	case "$got" in
	"$first"*"$last") ;;
	*) fail "$byte: label: socket_path: got '$got', want '$first'...'$last'" ;;
	esac
	stop_server $TMUX || fail "$byte: the label server does not stop"
	rm -f "$OUT/$bad"/*/l*
	TMUX="$TEST_TMUX -f/dev/null -Ltmpdir-bytes"

	# A name for the directory of the socket that is a file: the error has the
	# bytes of the directory. The two names are those of tmux and of retmux.
	rmdir "$OUT/$bad"/* || fail "$byte: rmdir"
	: >"$OUT/$bad/tmux-$uid"
	: >"$OUT/$bad/retmux-$uid"
	$TMUX new-session -d -s u cat >"$OUT/err" 2>&1 && fail "$byte: file: not refused"
	want=$(printf '%s/' "$OUT/$bad" | hex)
	case "$(hex <"$OUT/err")" in
	*"$want"*) ;;
	*) fail "$byte: file: error '$(od -c <"$OUT/err" | head -3)'" ;;
	esac
	rm "$OUT/$bad/tmux-$uid" "$OUT/$bad/retmux-$uid"

	# A directory that other users can use.
	mkdir "$OUT/$bad/tmux-$uid" "$OUT/$bad/retmux-$uid"
	chmod 777 "$OUT/$bad/tmux-$uid" "$OUT/$bad/retmux-$uid"
	$TMUX new-session -d -s u cat >"$OUT/err" 2>&1 && fail "$byte: mode: not refused"
	case "$(hex <"$OUT/err")" in
	*"$want"*) ;;
	*) fail "$byte: mode: error '$(od -c <"$OUT/err" | head -3)'" ;;
	esac
	rmdir "$OUT/$bad/tmux-$uid" "$OUT/$bad/retmux-$uid"
done
TMUX=
exit 0
