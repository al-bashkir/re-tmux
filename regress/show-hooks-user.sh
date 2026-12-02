#!/bin/sh

# show-hooks lists the user hooks (an @ option set with set-hook, and a hook
# made with set-hook -B) but not a plain @ option (tmux 9625fe3b5f "Show user
# hooks correctly with show-hooks").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g @plain 1 || fail "set @plain"
$TMUX set-hook -g @user-hook "display-message user" || fail "set-hook @user-hook"
$TMUX set-hook -g -B '@monitor:%*:#{pane_width}' || fail "set-hook -B"

out=$($TMUX show-hooks -g 2>&1)
echo "$out" | grep -q '^@user-hook "display-message user"$' ||
	fail "show-hooks -g has no user hook: $out"
echo "$out" | grep -q "^@monitor ''$" ||
	fail "show-hooks -g has no monitor hook: $out"
echo "$out" | grep -q '^@plain' &&
	fail "show-hooks -g shows a plain @ option: $out"

# Asking for one hook by name works as before.
out=$($TMUX show-hooks -g @user-hook 2>&1)
[ "$out" = '@user-hook "display-message user"' ] ||
	fail "show-hooks -g @user-hook: $out"

$TMUX kill-server 2>/dev/null
exit 0
