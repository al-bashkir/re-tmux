#!/bin/sh

# #{client_flags} of a control client gives every flag that is useful to
# show, in the order of tmux 3.8, with the age of pause-after in seconds and
# without a comma at the end.

PATH=/bin:/usr/bin
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
IN=$DIR/in
OUT=$DIR/out
PID=

cleanup()
{
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s t -x 40 -y 10 sleep 100 || fail "new-session failed"

# check NAME ATTACH-FLAGS REFRESH-FLAGS EXPECTED: a control client with these
# flags gives this text as #{client_flags}.
check()
{
	mkfifo "$IN"
	: >"$OUT"
	$TMUX -C attach-session -t t $2 <"$IN" >"$OUT" 2>&1 &
	PID=$!
	exec 3>"$IN"
	[ -n "$3" ] && echo "refresh-client -f $3" >&3
	# list-clients is a command that a read-only client may run.
	echo 'list-clients -F "<#{client_flags}>"' >&3
	want="<$4>"
	n=0
	until LC_ALL=C grep -qxF -- "$want" "$OUT"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: missing '$want': $(cat -v "$OUT")"
		sleep 0.1
	done
	exec 3>&-
	wait "$PID"
	PID=
	rm "$IN"
}

check "plain" "" "" "attached,focused,control-mode,UTF-8"
check "pause" "" "pause-after=3" "attached,focused,control-mode,pause-after=3,UTF-8"
check "no output" "" "no-output" "attached,focused,control-mode,no-output,UTF-8"
check "wait exit" "" "wait-exit" "attached,focused,control-mode,wait-exit,UTF-8"
check "new layouts" "" "new-layouts" "attached,focused,control-mode,new-layouts,UTF-8"
check "read only" "-r" "" "attached,focused,control-mode,ignore-size,read-only,UTF-8"
check "ignore size" "-f ignore-size" "" "attached,focused,control-mode,ignore-size,UTF-8"
check "no detach" "-f no-detach-on-destroy" "" \
	"attached,focused,control-mode,no-detach-on-destroy,UTF-8"
# A read-only client may not run refresh-client, so all flags are set at attach.
check "all" "-f read-only,ignore-size,no-detach-on-destroy,pause-after=20,no-output,wait-exit,new-layouts" "" \
	"attached,focused,control-mode,ignore-size,no-detach-on-destroy,no-output,wait-exit,new-layouts,pause-after=20,read-only,UTF-8"

$TMUX has-session -t t || fail "the server has gone"
exit 0
