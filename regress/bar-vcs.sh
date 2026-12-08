#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The words hg, fossil and terraform of @bar run a tool in the background, in the directory of the
# active pane, and show its result: hg and fossil the symbol, the counts of the changes and the
# branch (as git does); terraform the workspace of the directory, or N/A where there is no
# .terraform directory (nothing with @bar-terraform-hide). The server never waits for the tool. The
# part of hg needs hg, the part of fossil uses a fake fossil that the server finds on its PATH
# (set-environment -g PATH): fossil need not be installed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# row N: the row N of the screen counted from the bottom (1 is the last one), without the spaces at
# the end.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1 (want: $2)" '[ "$(row 1)" = "$want" ]'
}

# No configuration of the user for the tools, in the script and in the server (it starts from here).
HGUSER="t <t@example.com>"
HGRCPATH=
HGPLAIN=1
export HGUSER HGRCPATH HGPLAIN
unset TF_WORKSPACE

W="$D/it's a #work"
TF="$D/tf dir"
PLAIN="$D/plain"
FAKE="$D/fake"
mkdir "$W" "$TF" "$TF/.terraform" "$PLAIN" "$FAKE" || exit 1
echo staging >"$TF/.terraform/environment"

# A fossil that is installed: the branch, then one edited file.
cat >"$FAKE/fossil" <<'EOF'
#!/bin/sh
case "$1 $2" in
"branch current") echo trunk ;;
"changes --differ") echo "EDITED     a.c" ;;
*) exit 1 ;;
esac
EOF
chmod +x "$FAKE/fossil" || exit 1

$TMUX new -d -x120 -y24 -s main -c "$PLAIN" cat || fail "new failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g status-interval 1 || fail "set failed"
$TMUX set -g @bar-style bg=colour236,fg=colour253 || fail "set failed"
for w in hg fossil terraform; do
	$TMUX set -g "@bar-$w-interval" 1 || fail "set failed"
done
$TMUX set-environment -g PATH "$FAKE:$PATH" || fail "set-environment failed"
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# hg: a directory that is hard to quote; clean, one added file, a directory that is no repository.
if command -v hg >/dev/null 2>&1; then
	# In the directory: hg reads a # in a path argument as the start of a branch name.
	(cd "$W" && hg init) || fail "hg init failed"
	$TMUX new-window -n hg -c "$W" cat || fail "new-window failed"
	$TMUX set -g @bar hg || fail "set failed"
	wait_row "a clean hg repository is not shown" " ✓ default"
	echo two >"$W/new"
	(cd "$W" && hg add new) || fail "hg add failed"
	wait_row "an added file is not counted" " ! 1A default"
	echo three >"$W/junk"
	wait_row "an unknown file is counted" " ! 1A 1? default"
	$TMUX set -g @bar-hg-no-untracked-files on || fail "set failed"
	wait_row "no-untracked-files counts an unknown file" " ! 1A default"
	$TMUX set -gu @bar-hg-no-untracked-files || fail "set failed"
	$TMUX select-window -t main:0 || fail "select-window failed"
	wait_row "a directory that is no repository has a block" ""
	# A pane in a subdirectory of the repository shows the repository, as git does. (The last
	# result of the word is now the empty one above, so only the subdirectory's own run shows it.)
	mkdir "$W/sub dir" || fail "mkdir failed"
	$TMUX new-window -n hgsub -c "$W/sub dir" cat || fail "new-window failed"
	wait_row "a subdirectory of the repository is not shown" " ! 1A 1? default"
	$TMUX select-window -t main:0 || fail "select-window failed"
	wait_row "a directory that is no repository has a block" ""
	$TMUX set -g @bar-hg-no-repo-message none || fail "set failed"
	wait_row "the no repository message is not shown" " none"
else
	echo "hg is not installed: the part of hg is skipped"
fi

# fossil (the fake one).
$TMUX new-window -n fossil -c "$PLAIN" cat || fail "new-window failed"
$TMUX set -g @bar fossil || fail "set failed"
wait_row "fossil is not shown" " ! 1M trunk"
$TMUX set -g @bar-fossil-current-symbol '*' || fail "set failed"
$TMUX set -g @bar-fossil-diff-symbol '*' || fail "set failed"
wait_row "the symbol is not shown" " * 1M trunk"

# terraform: a workspace, no .terraform, and hide.
$TMUX new-window -n tf -c "$TF" cat || fail "new-window failed"
$TMUX set -g @bar terraform || fail "set failed"
wait_row "the workspace is not shown" " ⚙️ staging"
$TMUX set -g @bar-terraform-label TF || fail "set failed"
wait_row "the label is not shown" " ⚙️ TF staging"
$TMUX set -gu @bar-terraform-label || fail "set failed"
$TMUX select-window -t main:0 || fail "select-window failed"
wait_row "a directory with no .terraform does not show N/A" " ⚙️ N/A"
$TMUX set -g @bar-terraform-hide on || fail "set failed"
wait_row "N/A is shown with hide" ""
$TMUX select-window -t main:tf || fail "select-window failed"
wait_row "hide hides the workspace" " ⚙️ staging"

cleanup
exit 0
