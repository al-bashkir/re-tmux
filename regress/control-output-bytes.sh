#!/bin/sh

# %output in control mode has printable bytes as they are (also bytes of UTF-8
# characters and runs of them), and control characters and backslash as
# three digit octal escapes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15

$TMUX -f/dev/null new -d -x40 -y10 "sleep 1; printf 'abc\\\\\\\\def \303\251 end\\n'; sleep 5" || exit 1
(sleep 3) | $TMUX -C attach >"$D/out"

# The pane prints: abc, two backslashes, def, a space, e acute (UTF-8), end,
# newline.
want=$(printf '%%output %%0 abc\\134\\134def \303\251 end\\015\\012')
grep -a -F -q "$want" "$D/out" || { echo "no %output line like: $want"; cat -v "$D/out"; exit 1; }
exit 0
