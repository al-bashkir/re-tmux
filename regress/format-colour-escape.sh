#!/bin/sh

# The format modifier c with the argument f or b gives the SGR escape sequence
# of a colour, for the foreground (f) or the background (b, which wins over f)
# (tmux e9396e59d9). "none" is a reset. A name that is not a colour is empty.
# Without the argument c still gives the RGB value.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
hex() { od -An -tx1 | tr -d ' \n'; }
E=$(printf '\033')
# check $format $wanted: the format is expanded in a command that prints it in hex (display-message
# -p changes the escape character to _).
check() {
	got=$($TMUX run-shell "printf '%s' '$1' | od -An -tx1 | tr -d ' \\n'")
	want=$(printf '%s' "$2" | hex)
	[ "$got" = "$want" ] || fail "$1: '$got' (wanted '$want' for '$2')"
}

$TMUX new -d -x40 -y10 'sleep 100' || exit 1

check '#{c/f:red}' "${E}[31m"
check '#{c/b:red}' "${E}[41m"
check '#{c/fb:red}' "${E}[41m"
check '#{c/f:brightred}' "${E}[91m"
check '#{c/b:brightred}' "${E}[101m"
check '#{c/f:colour123}' "${E}[38;5;123m"
check '#{c/b:colour123}' "${E}[48;5;123m"
check '#{c/f:#ff8000}' "${E}[38;2;255;128;0m"
check '#{c/b:#ff8000}' "${E}[48;2;255;128;0m"
check '#{c/f:default}' "${E}[39m"
check '#{c/b:default}' "${E}[49m"
check '#{c/f:terminal}' "${E}[39m"
check '#{c/f:none}' "${E}[0m"
check '#{c/b:NONE}' "${E}[0m"
check '#{c/f:bogus}' ""
check '#{c/b:8}' ""
check '#{c/f:themegreen}' "${E}[32m"
# The colour is expanded as a format first.
$TMUX set -g @col blue || exit 1
check '#{c/b:#{@col}}' "${E}[44m"
# Without the argument (or with another one) it is the RGB value as before.
check '#{c:red}' "800000"
check '#{c:#ff8000}' "ff8000"
check '#{c/x:red}' "800000"
check '#{c:none}' ""

$TMUX kill-server 2>/dev/null
exit 0
