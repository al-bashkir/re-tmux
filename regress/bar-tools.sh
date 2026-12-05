#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The words kubernetes-context and krbtgt of @bar run a tool in the background and show its
# result. The tools here are fakes: scripts in a directory that is first in the PATH of the server
# (set-environment -g PATH, before @bar is set), so a kubectl or klist that is installed is never
# run. Checks: the text of both words and some options; a principal that is hostile shell text is
# one literal word; a tool that never ends runs once only, however often the bar is drawn; a tool
# that fails (exit 127, as a tool that is not installed) shows the failed text of the word.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUTER="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null"
# The servers under test (the bar), and an outer server for each: its pane runs a client of the
# server under test, so capture-pane shows what the bar draws.
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUXH="$TEST_TMUX -f/dev/null -Ltest2"
TMUXF="$TEST_TMUX -f/dev/null -Ltest3"
OUT="$OUTER -Ltest-o1"
OUTH="$OUTER -Ltest-o2"
OUTF="$OUTER -Ltest-o3"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
FAKE="$D/fake"
HANG="$D/hang-$$"
FAILD="$D/fail"
O=$OUT

# hang_pids: the pids of the fake tool that never ends (its script path is in the arguments).
hang_pids() { ps -eo pid,args | grep "[h]ang-$$/kubectl" | while read -r pid rest; do echo "$pid"; done; }
cleanup() {
	for pid in $(hang_pids); do kill "$pid" 2>/dev/null; done
	stop_server $OUT
	stop_server $OUTH
	stop_server $OUTF
	stop_server $TMUX
	stop_server $TMUXH
	stop_server $TMUXF
	rm -rf "$D"
}
fail() { echo "$1"; echo "$($O capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# row N: the row N of the screen of $O counted from the bottom (1 is the last one), without the
# spaces at the end.
row() { $O capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}

# fake DIR NAME BODY: a tool in DIR that runs the script BODY.
fake() {
	printf '#!/bin/sh\n%s\n' "$3" >"$1/$2" || exit 1
	chmod +x "$1/$2" || exit 1
}

# start INNER OUTER FAKEDIR: a server under test with the fake tools first in its PATH, one
# session, and an outer server with a client of it.
start() {
	INNER=$1
	$1 new -d -x120 -y24 -s main cat || fail "new failed"
	$1 set -s escape-time 0 || fail "set failed"
	$1 set -g status-interval 1 || fail "set failed"
	$1 set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
	$1 set-environment -g PATH "$3:/usr/bin:/bin" || fail "set-environment failed"
	$2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $1 -u attach -t main" ||
		fail "new failed"
	wait_until "the client did not attach" '[ -n "$($INNER list-clients 2>/dev/null)" ]'
}

mkdir "$FAKE" "$HANG" "$FAILD" || exit 1

# kubectl: the context, the user, the cluster and the namespace. klist: the list of caches with
# -l, else the tickets of a cache.
fake "$FAKE" kubectl "printf 'ctx\nalice\nprod\ndev\n'"
fake "$FAKE" klist 'case "$1" in
-l) printf "Principal name    Cache name\n--------------    ----------\nalice@EX.COM      KCM:1000:1\n" ;;
*) printf "Ticket cache: KCM:1000\nValid starting     Expires            Service principal\n12/05/26 09:00:00  12/05/26 19:00:00  krbtgt/EX.COM@EX.COM\n" ;;
esac'

start "$TMUX" "$OUT" "$FAKE"

# kubernetes-context.
$TMUX set -g @bar-kubernetes-context-interval 1 || fail "set failed"
$TMUX set -g @bar kubernetes-context || fail "set failed"
wait_row "the context is not shown" " alice@prod:dev"
$TMUX set -g @bar-kubernetes-context-hide-user on || fail "set failed"
wait_row "hide-user does not hide the user" " prod:dev"
$TMUX set -gu @bar-kubernetes-context-hide-user || fail "set failed"
$TMUX set -g @bar-kubernetes-context-show-only-context on || fail "set failed"
wait_row "show-only-context does not show the context" " ctx"
$TMUX set -g @bar-kubernetes-context-label K8s || fail "set failed"
wait_row "the label is not shown" " K8s ctx"
$TMUX set -gu @bar-kubernetes-context-show-only-context || fail "set failed"
$TMUX set -gu @bar-kubernetes-context-label || fail "set failed"
wait_row "the context is not shown again" " alice@prod:dev"

# krbtgt: no principal, no block. The principal 'alice' finds the cache of alice@EX.COM.
$TMUX set -g @bar-krbtgt-interval 1 || fail "set failed"
$TMUX set -g @bar krbtgt || fail "set failed"
wait_row "krbtgt shows a block with no principal" ""
$TMUX set -g @bar-krbtgt-principal alice || fail "set failed"
wait_row "the expiry time is not shown" " alice@ 19:00:00"
$TMUX set -g @bar-krbtgt-label KRB || fail "set failed"
wait_row "the label is not shown" " KRB alice@ 19:00:00"
$TMUX set -gu @bar-krbtgt-label || fail "set failed"
# A principal that has no cache: a dash. (Another command, so its own first result is awaited; the
# word shows the last result of the word until then.)
$TMUX set -g @bar-krbtgt-principal bob || fail "set failed"
wait_row "a principal with no cache is not shown with a dash" " bob@ -"
# A principal that is shell text is one word: it runs nothing.
$TMUX set -g @bar-krbtgt-principal "x; touch $D/pwn" || fail "set failed"
wait_row "a hostile principal is not shown" " x; touch $D/pwn@ -"
[ ! -e "$D/pwn" ] || fail "a principal ran as shell text"

# A tool that never ends: one process only, though the interval is 1 s and the bar is drawn
# every second. It ends once (the marker file), so no tool is left when the script ends.
fake "$HANG" kubectl "if [ -e '$HANG/seen' ]; then exit 1; fi
: >'$HANG/seen'
while :; do sleep 1; done"
start "$TMUXH" "$OUTH" "$HANG"
O=$OUTH
$TMUXH set -g @bar-kubernetes-context-interval 1 || fail "set failed"
$TMUXH set -g @bar kubernetes-context || fail "set failed"
wait_until "the tool that never ends did not start" '[ -n "$(hang_pids)" ]'
n=0
while [ $n -lt 4 ]; do
	sleep 1
	n=$((n + 1))
	[ "$(hang_pids | wc -l)" -le 1 ] || fail "more than one tool that never ends runs"
done
[ "$(hang_pids | wc -l)" -eq 1 ] || fail "the tool that never ends is not running"
pid=$(hang_pids)
child=$(ps -eo pid,ppid | while read -r p pp; do [ "$pp" = "$pid" ] && echo "$p"; done | head -n 1)
kill "$pid" || fail "kill failed"
if [ -n "$child" ]; then
	wait_until "the child of the tool that never ends did not end" '! kill -0 "$child" 2>/dev/null'
fi
wait_until "the tool that never ends did not end" '[ "$(hang_pids | wc -l)" -eq 0 ]'
# The next run fails at once (the marker), and the word shows its failed text.
wait_row "a tool that was killed does not show the failed text" " kubeconfig not valid"
[ "$(hang_pids | wc -l)" -eq 0 ] || fail "a second tool that never ends runs"

# A tool that fails with 127 (as a tool that is not installed): the failed text, or nothing.
fake "$FAILD" kubectl "exit 127"
start "$TMUXF" "$OUTF" "$FAILD"
O=$OUTF
$TMUXF set -g @bar-kubernetes-context-interval 1 || fail "set failed"
$TMUXF set -g @bar kubernetes-context || fail "set failed"
wait_row "a failed tool does not show kubeconfig not valid" " kubeconfig not valid"
$TMUXF set -g @bar-kubernetes-context-hide-no-config on || fail "set failed"
wait_row "hide-no-config does not hide the failed text" ""

cleanup
exit 0
