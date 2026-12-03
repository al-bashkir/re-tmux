#!/bin/sh

# An assignment inside a true %if nested in a false %if is not made: every
# %if on the stack must be true.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp) || exit 1
trap "rm -f $TMP" 0 1 15
cat <<'EOT' >$TMP
%if 0
%if 1
FOO=bar
%hidden HID=bar
%endif
%endif
%if 1
%if 1
YES=baz
%endif
%endif
set -g @foo "[$FOO]"
set -g @hid "[$HID]"
set -g @yes "[$YES]"
EOT

$TMUX -f/dev/null new -d || exit 1
$TMUX source $TMP || exit 1
[ "$($TMUX show -gv @foo)" = "[]" ] || exit 1
[ "$($TMUX show -gv @hid)" = "[]" ] || exit 1
[ "$($TMUX show -gv @yes)" = "[baz]" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
