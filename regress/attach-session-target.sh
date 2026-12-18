#!/bin/sh

# The target of attach-session is a session when it has no ":" and no "." in
# it, so "=name", a prefix of a name, an id ($1) and a pattern name sessions,
# and "can't find session: X" is the error. A target with a ":" or a "." names
# a window or a pane (the session is the first part). retmux looked for a pane
# when the target had other characters than ":" and "." at the start, so
# "attach -t nosuch" said "can't find pane" and "attach -t =name" did not find
# the session. The command runs in no terminal, so a target that is found ends
# with "open terminal failed: not a terminal".

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -x 80 -y 24 -s alpha -n w0 sleep 100 ||
	fail "new-session failed"
$TMUX new-window -d -t alpha:1 -n win1 sleep 100 || fail "new-window failed"
$TMUX split-window -d -t alpha:1 sleep 100 || fail "split-window failed"
$TMUX new-session -d -x 80 -y 24 -s alpine -n wa sleep 100 ||
	fail "new-session failed"
$TMUX new-session -d -x 80 -y 24 -s gamma -n wd sleep 100 ||
	fail "new-session failed"
$TMUX new-session -d -x 80 -y 24 -s zeta -n win1 sleep 100 ||
	fail "new-session failed"
$TMUX new-session -d -x 80 -y 24 -s five -n wx sleep 100 ||
	fail "new-session failed"

cat >"$OUT/want.txt" <<'EOF'
nosuch => can't find session: nosuch
alpha => open terminal failed: not a terminal
alp => can't find session: alp
alph => open terminal failed: not a terminal
al* => can't find session: al*
=alpha => open terminal failed: not a terminal
=alp => can't find session: alp
: => open terminal failed: not a terminal
. => open terminal failed: not a terminal
alpha: => open terminal failed: not a terminal
alpha:1 => open terminal failed: not a terminal
alpha:1.1 => open terminal failed: not a terminal
alpha:win1 => open terminal failed: not a terminal
nosuch:0 => can't find session: nosuch
alpha:nosuch => can't find window: nosuch
alpha:9 => can't find window: 9
nosuch.1 => can't find window: nosuch
%1 => open terminal failed: not a terminal
@1 => open terminal failed: not a terminal
$1 => open terminal failed: not a terminal
$99 => can't find session: $99
win1 => can't find session: win1
w0 => can't find session: w0
wd => can't find session: wd
1 => can't find session: 1
1.1 => can't find window: 1
.1 => can't find pane: 1
:1 => can't find window: 1
:win1 => can't find window: win1
zeta: => open terminal failed: not a terminal
gamma:0.0 => open terminal failed: not a terminal
- => can't find session: -
+ => can't find session: +
{last} => can't find session: {last}
{marked} => no marked target
{mouse} => no mouse target
EOF
sed 's/ => .*//' "$OUT/want.txt" >"$OUT/targets.txt"
: >"$OUT/got.txt"
while IFS= read -r t; do
	got=$($TMUX attach-session -t "$t" </dev/null 2>&1)
	printf '%s => %s\n' "$t" "$got" >>"$OUT/got.txt"
done <"$OUT/targets.txt"
cmp -s "$OUT/want.txt" "$OUT/got.txt" ||
	fail "the targets differ: $(diff "$OUT/want.txt" "$OUT/got.txt")"

exit 0
