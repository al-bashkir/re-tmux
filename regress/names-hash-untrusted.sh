#!/bin/sh

# In a pane title, a pane path or a window name set by an escape sequence from
# a program in the pane only #( is changed (to _(), so that it cannot run a
# command. A # that is followed by anything else is kept: #[ is a style and is
# useful (tmux 96899dc527; before it every # was changed, 64e83caf04).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# check $got $expected $what
check() { [ "$1" = "$2" ] || fail "$3: '$1' (wanted '$2')"; }

$TMUX new -d -x40 -y10 -s s1 -n w1 'sleep 100' || exit 1
$TMUX set -g allow-set-title on || exit 1
$TMUX set -g allow-rename on || exit 1

tty=$($TMUX display -p '#{pane_tty}')
printf '\033]2;u#u #[x] #{y} #(z)\007\033]7;/tmp/d#d#(e)\007\033kk#k#(f)\033\\' >"$tty"
i=0
want='u#u #[x] #{y} _(z)|/tmp/d#d_(e)|k#k_(f)'
while [ $i -lt 50 ]; do
	got=$($TMUX display -p '#{pane_title}|#{pane_path}|#W')
	[ "$got" = "$want" ] && break
	sleep 0.1
	i=$((i + 1))
done
check "$got" "$want" "title, path and window name"

# ## before ( is not a start, the second # is: it is changed.
printf '\033]2;a##(b)\007' >"$tty"
i=0
while [ $i -lt 50 ]; do
	got=$($TMUX display -p '#{pane_title}')
	[ "$got" = 'a#_(b)' ] && break
	sleep 0.1
	i=$((i + 1))
done
check "$got" 'a#_(b)' "title with ##("

# A title set by a command is not changed (## is a # when the argument is expanded).
$TMUX select-pane -T 't#t##(u)' || exit 1
check "$($TMUX display -p '#{pane_title}')" 't#t#(u)' "select-pane -T"

$TMUX kill-server 2>/dev/null
exit 0
