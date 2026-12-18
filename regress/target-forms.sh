#!/bin/sh

# The forms of a target (-t) for a session, window and pane: $id, @id, %id,
# =exact names, prefix and fnmatch patterns, ambiguous names, {start} {end}
# {last} {next} {previous} with +N and -N, the pane tokens {top} {bottom}
# {left} {right} {top-left} {up-of} and so on, ":" and "." as separators, ~ and
# {marked}, {mouse} with no mouse, the texts of the errors for each kind of
# target and the names of clients (with and without /dev/ and a colon at the
# end). The "current" session, window and pane come from $TMUX_PANE.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="$TEST_TMUX -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# Session alpha has the windows 0 (w0), 1 (win1, four panes), 2 (win2) and 5
# (five); the sessions alpine, beta, b.eta and gamma have one window each.
# The pane ids of alpha are %0, %1 (window 1, pane 0), %5, %6, %4, %2 and %3.
$TMUX new-session -d -x 80 -y 24 -s alpha -n w0 sleep 100 ||
	fail "new-session failed"
$TMUX new-window -d -t alpha:1 -n win1 sleep 100 || fail "new-window failed"
$TMUX new-window -d -t alpha:2 -n win2 sleep 100 || fail "new-window failed"
$TMUX new-window -d -t alpha:5 -n five sleep 100 || fail "new-window failed"
$TMUX split-window -d -t alpha:1 sleep 100 || fail "split-window failed"
$TMUX split-window -d -h -t alpha:1.0 sleep 100 || fail "split-window failed"
$TMUX split-window -d -h -t alpha:1.1 sleep 100 || fail "split-window failed"
$TMUX new-session -d -x 80 -y 24 -s alpine -n wa sleep 100 ||
	fail "new-session failed"
$TMUX new-session -d -x 80 -y 24 -s beta -n wb sleep 100 ||
	fail "new-session failed"
$TMUX new-session -d -x 80 -y 24 -s b.eta -n wc sleep 100 ||
	fail "new-session failed"
$TMUX new-session -d -x 80 -y 24 -s gamma -n wd sleep 100 ||
	fail "new-session failed"
$TMUX select-layout -t alpha:1 tiled || fail "select-layout failed"
$TMUX select-window -t alpha:0 || fail "select-window failed"
$TMUX select-window -t alpha:2 || fail "select-window failed"
$TMUX select-window -t alpha:0 || fail "select-window failed"
$TMUX select-pane -t alpha:1.2 || fail "select-pane failed"
$TMUX select-pane -t alpha:1.0 || fail "select-pane failed"

got=$($TMUX list-panes -t alpha:1 \
	-F '#{pane_index}=#{pane_id}:#{pane_left},#{pane_top}' | tr '\n' ' ')
[ "$got" = '0=%1:0,0 1=%5:40,0 2=%6:0,12 3=%4:40,12 ' ] ||
	fail "the panes of alpha:1: '$got'"

# The result of display-message for a target is session:window.pane; a target
# that is not found (display-message accepts it) gives ":.". The current pane
# is %1.
resolve()
{
	printf '%s => ' "$1"
	TMUX_PANE=%1 $TMUX display-message -p -t "$1" \
		'#{session_name}:#{window_index}.#{pane_index}' 2>&1
}

cat >"$OUT/want.txt" <<'EOF'
alpha => alpha:0.0
alpha: => alpha:0.0
alpha:1 => alpha:1.0
alpha:win1 => alpha:1.0
alpha:win => alpha:1.0
alpha:wi* => alpha:1.0
alpha:w?n1 => alpha:1.0
alpha:=win1 => alpha:1.0
alpha:=win => alpha:0.0
alpha:1.0 => alpha:1.0
alpha:1.2 => alpha:1.2
alpha:1.9 => alpha:1.0
alpha:1. => alpha:1.0
alpha:.2 => alpha:0.0
alpha:. => alpha:0.0
: => alpha:0.0
:. => alpha:0.0
:1 => alpha:1.0
:win1 => alpha:1.0
:1.1 => alpha:1.1
:win1.1 => alpha:1.1
.1 => alpha:0.0
.9 => alpha:0.0
1 => alpha:1.0
1.1 => alpha:1.1
win1 => alpha:1.0
win1.1 => alpha:1.1
five => alpha:5.0
5 => alpha:5.0
9 => :.
-1 => alpha:0.0
alp => :.
alph => alpha:0.0
alpi => alpine:0.0
al => :.
=alpha => :.
=alp => :.
=alpha:1 => alpha:1.0
alpha:=1 => alpha:1.0
=alpha:=win1 => alpha:1.0
$0 => alpha:0.0
$1 => alpine:0.0
$99 => :.
@0 => alpha:0.0
@1 => alpha:1.0
@99 => :.
%0 => alpha:0.0
%1 => alpha:1.0
%3 => alpha:5.0
%99 => :.
alpha:@1 => alpha:1.0
alpha:@1.0 => alpha:1.0
@1.1 => alpha:1.1
@1.%1 => alpha:1.0
%1.1 => :.
$0:@1 => alpha:1.0
$0:1 => alpha:1.0
$0:1.1 => alpha:1.1
alpha:{start} => alpha:0.0
alpha:{end} => alpha:5.0
alpha:{last} => alpha:2.0
alpha:{next} => alpha:1.0
alpha:{previous} => alpha:5.0
alpha:{start}+1 => alpha:0.0
alpha:{end}-1 => alpha:0.0
alpha:{start}-1 => alpha:0.0
alpha:{end}+1 => alpha:0.0
alpha:{next}+1 => alpha:0.0
alpha:{last}+1 => alpha:0.0
alpha:+ => alpha:1.0
alpha:- => alpha:5.0
alpha:+1 => alpha:1.0
alpha:-1 => alpha:5.0
alpha:+2 => alpha:2.0
alpha:-2 => alpha:2.0
alpha:+9 => alpha:1.0
alpha:-9 => alpha:5.0
alpha:1+ => alpha:0.0
alpha:1+1 => alpha:0.0
alpha:+1.1 => alpha:1.1
alpha:{next}.1 => alpha:1.1
alpha:{last}.1 => alpha:2.0
+ => alpha:0.0
- => alpha:0.0
+1 => alpha:0.0
-1 => alpha:0.0
{start} => :.
{end} => :.
{last} => alpha:2.0
{next} => alpha:0.0
{previous} => alpha:0.0
{start}: => :.
{end}: => :.
{next}: => :.
{last}: => :.
{previous}: => :.
alpha:1.{top} => alpha:1.1
alpha:1.{bottom} => alpha:1.3
alpha:1.{left} => alpha:1.2
alpha:1.{right} => alpha:1.3
alpha:1.{top-left} => alpha:1.0
alpha:1.{top-right} => alpha:1.1
alpha:1.{bottom-left} => alpha:1.2
alpha:1.{bottom-right} => alpha:1.3
alpha:1.{up-of} => alpha:1.2
alpha:1.{down-of} => alpha:1.2
alpha:1.{left-of} => alpha:1.1
alpha:1.{right-of} => alpha:1.1
alpha:1.{last} => alpha:1.2
alpha:1.{next} => alpha:1.1
alpha:1.{previous} => alpha:1.3
alpha:1.{active} => alpha:1.0
alpha:1.{bogus} => alpha:1.0
alpha:1.{ => alpha:1.0
alpha:1.{top => alpha:1.0
alpha:1.+ => alpha:1.1
alpha:1.- => alpha:1.3
alpha:1.+1 => alpha:1.1
alpha:1.-1 => alpha:1.3
alpha:1.+9 => alpha:1.1
alpha:1.-9 => alpha:1.3
alpha:1.2+1 => alpha:1.0
alpha:1.0-1 => alpha:1.0
{top} => alpha:0.0
{bottom} => alpha:0.0
{left} => alpha:0.0
{right} => alpha:0.0
{top-left} => alpha:0.0
{up-of} => :.
{down-of} => :.
{left-of} => :.
{right-of} => :.
{mouse} => :.
{marked} => :.
= => :.
=: => alpha:0.0
=. => alpha:0.0
~ => :.
~: => :.
~. => :.
alpha:{marked} => alpha:0.0
alpha:~ => alpha:0.0
alpha:1.~ => alpha:1.0
{bogus} => :.
alpha:{bogus} => alpha:0.0
b => :.
be => beta:0.0
beta => beta:0.0
b.eta => :.
b\.eta => :.
=beta => :.
=b => :.
bet => beta:0.0
a* => :.
a?pha => alpha:0.0
al* => :.
alp* => :.
*pha => alpha:0.0
*ph* => alpha:0.0
*l* => :.
alpha:win* => alpha:1.0
alpha:w* => alpha:0.0
alpha:* => alpha:0.0
alpha:*1 => alpha:1.0
alpha:2* => alpha:0.0
alpha:fiv => alpha:5.0
alpha:five.0 => alpha:5.0
alpha:five.1 => alpha:5.0
=gamma:wd => gamma:0.0
gamma:=wd => gamma:0.0
gamma:wd.0 => gamma:0.0
gamma.0 => gamma:0.0
gamma:.0 => gamma:0.0
gamma:0.0 => gamma:0.0
nosuch => :.
alpha:nosuch => alpha:0.0
nosuch:0 => :.
alpha:nosuch.0 => alpha:0.0
alpha:win1.nosuch => alpha:1.0
alpha:1.nosuch => alpha:1.0
alpha:1.xyz => alpha:1.0
alpha:1.1x => alpha:1.0
alpha:1x => alpha:0.0
alpha:1x.1 => alpha:0.0
alpha:99.0 => alpha:0.0
alpha:-5 => alpha:5.0
alpha:1:1 => alpha:0.0
alpha:1.1.1 => alpha:1.0
alpha.1:1 => :.
alpha.1 => alpha:0.0
alpha.0.1 => alpha:0.0
alpha:1.1:1 => alpha:1.0
:: => alpha:0.0
.. => alpha:0.0
:.: => alpha:0.0
EOF
sed 's/ => .*//' "$OUT/want.txt" >"$OUT/targets.txt"
: >"$OUT/got.txt"
while IFS= read -r t; do
	resolve "$t" >>"$OUT/got.txt"
done <"$OUT/targets.txt"
cmp -s "$OUT/want.txt" "$OUT/got.txt" ||
	fail "the targets differ: $(diff "$OUT/want.txt" "$OUT/got.txt")"

# {last} for a pane is the last pane of the window of the current pane.
got=$(TMUX_PANE=%1 $TMUX display-message -p -t '{last}' '#{pane_id}')
[ "$got" = '%2' ] || fail "{last}: '$got'"

# The texts of the errors for each type of target (current pane %1).
# check WANT ARGS...: the exit status and the output of the command.
check()
{
	want=$1
	shift
	got=$(TMUX_PANE=%1 $TMUX "$@" 2>&1)
	got="$?:$got"
	[ "$got" = "$want" ] || fail "$*: got '$got', want '$want'"
}
check "1:can't find window: nosuch" select-window -t nosuch
check "1:can't find window: 9" select-window -t alpha:9
check "1:can't find session: nosuch" select-window -t nosuch:0
check "1:can't find window: alp" select-window -t =alp
check "1:can't find window: alp" select-window -t alp
check "1:can't find window: al*" select-window -t 'al*'
check "1:can't find session: \$99" select-window -t '$99'
check "1:can't find window: @99" select-window -t '@99'
check "1:can't find pane: %99" select-window -t '%99'
check "1:no marked target" select-window -t '{marked}'
check "1:no mouse target" select-window -t '{mouse}'
check "1:no marked target" select-window -t '~'
check "1:can't find window: {bogus}" select-window -t '{bogus}'
check "0:" select-window -t ''
check "0:" select-window -t 'alpha:{start}'
check "1:can't find pane: nosuch" select-pane -t nosuch
check "1:can't find pane: 9" select-pane -t alpha:1.9
check "0:" select-pane -t 'alpha:1.{top}'
check "1:no marked target" select-pane -t '{marked}'
check "1:no mouse target" select-pane -t '{mouse}'
check "1:can't find pane: {up-of}" select-pane -t '{up-of}'
check "1:can't find session: nosuch" select-pane -t nosuch:1.1
check "1:can't find window: nosuch" select-pane -t alpha:nosuch.1
check "1:can't find pane: %99" select-pane -t '%99'
check "1:can't find session: nosuch" list-windows -t nosuch
check "1:can't find session: alp" list-windows -t =alp
check "1:can't find session: alp" list-windows -t alp
check "1:can't find session: \$9" list-windows -t '$9'
check "1:no marked target" list-windows -t '{marked}'
check "1:can't find window: nosuch" list-panes -t nosuch
check "1:can't find window: 9" list-panes -t alpha:9
check "1:can't find window: @9" list-panes -t '@9'
check "1:can't specify pane here" new-window -t alpha:1.1
check "1:create window failed: index 1 in use" new-window -d -t alpha:1.
check "1:can't find session: nosuch" has-session -t nosuch
check "1:can't find session: alp" has-session -t =alp
check "1:can't find session: alp" has-session -t alp
check "0:" has-session -t ''
check "0:" has-session -t alpha
check "0:" has-session -t =alpha
check "0:" has-session -t alph
check "1:can't find window: nosuch" rename-window -t nosuch x
check "1:can't find pane: nosuch" resize-pane -t nosuch
check "1:can't find pane: nosuch" kill-pane -t nosuch
check "1:can't find window: nosuch" kill-window -t nosuch
check "1:can't find pane: nosuch" swap-pane -s nosuch
check "1:can't find pane: nosuch" swap-pane -s alpha:1.0 -t nosuch
check "1:can't find window: nosuch" swap-window -s nosuch
check "1:can't find window: nosuch" link-window -s nosuch
check "1:can't find window: nosuch" move-window -s alpha:1 -t nosuch
check "1:can't find pane: nosuch" join-pane -s nosuch
check "1:can't find pane: nosuch" send-keys -t nosuch x
check "1:can't find pane: nosuch" capture-pane -t nosuch
check "1:no current client" switch-client -t nosuch
check "1:can't find session: nosuch" kill-session -t nosuch
check "1:no such session: nosuch" show-options -t nosuch
check "1:no such session: nosuch" set-option -t nosuch status on
check "1:no such session: nosuch" set-option -w -t nosuch status on

# The marked pane: {marked} and ~ name it, in the current session and window
# ~ is the marked pane only when it stands alone.
$TMUX select-pane -m -t alpha:1.1 || fail "select-pane -m failed"
for t in '{marked}' '~'; do
	got=$(resolve "$t")
	[ "$got" = "$t => alpha:1.1" ] || fail "the marked pane: '$got'"
done
got=$(resolve 'alpha:~')
[ "$got" = 'alpha:~ => alpha:0.0' ] || fail "alpha:~: '$got'"
got=$(resolve '~:')
[ "$got" = '~: => :.' ] || fail "~:: '$got'"
$TMUX select-pane -M || fail "select-pane -M failed"
got=$(resolve '{marked}')
[ "$got" = '{marked} => :.' ] || fail "the pane after -M: '$got'"
check "1:no marked target" select-pane -t '{marked}'

# Clients: a client in a pane of a second server, in the session gamma. Its
# name can be given with or without /dev/, and with a colon at the end.
$TMUX2 new-session -d -x 80 -y 24 -s a \
	"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t gamma" ||
	fail "new-session of the outer server failed"
n=0
while [ "$($TMUX list-clients -F '#{client_session}' 2>/dev/null)" != gamma ]; do
	n=$((n + 1))
	[ $n -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done
CN=$($TMUX list-clients -F '#{client_name}')
case $CN in
/dev/*) ;;
*) fail "the name of the client: '$CN'" ;;
esac
# switch_check ARG WANT: switch the client named ARG to alpha, then back.
switch_check()
{
	got=$($TMUX switch-client -c "$1" -t alpha 2>&1)
	[ "$got" = "$2" ] || fail "switch-client -c '$1': got '$got', want '$2'"
	s=$($TMUX list-clients -F '#{client_session}')
	if [ -z "$2" ]; then
		[ "$s" = alpha ] || fail "switch-client -c '$1': in '$s'"
		$TMUX switch-client -c "$CN" -t gamma || fail "switch back failed"
	else
		[ "$s" = gamma ] || fail "switch-client -c '$1': in '$s'"
	fi
}
switch_check "$CN" ''
switch_check "$CN:" ''
switch_check "${CN#/dev/}" ''
switch_check "${CN#/dev/}:" ''
switch_check nosuch "can't find client: nosuch"
switch_check /dev/nosuch "can't find client: /dev/nosuch"
switch_check "${CN%?}" "can't find client: ${CN%?}"
check "1:can't find client: nosuch" detach-client -t nosuch
check "1:can't find session: nosuch" switch-client -t nosuch

exit 0
