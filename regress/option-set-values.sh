#!/bin/sh

# set-option checks the value of an option by its type. A flag with no value is
# toggled, and a value that is not on, off, yes, no, 1 or 0 is refused. A choice
# with no value goes between its first two values, and an unknown value is
# refused. A number, a key, a colour, a style, a pattern and a shell are checked,
# and an add (-a) to a string that fails the check keeps the old string.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
want() {
	[ "$2" = "$3" ] || fail "$1: '$2', not '$3'"
}

$TMUX new -d -x80 -y24 cat || exit 1

# A flag: no value toggles, and the words are not case sensitive.
want "flag default" "$($TMUX show -gv exit-empty)" "on"
$TMUX set -g exit-empty || fail "toggle"
want "toggle off" "$($TMUX show -gv exit-empty)" "off"
$TMUX set -g exit-empty || fail "toggle again"
want "toggle on" "$($TMUX show -gv exit-empty)" "on"
for v in off OFF No 0; do
	$TMUX set -g exit-empty on
	$TMUX set -g exit-empty "$v" || fail "flag $v"
	want "flag $v" "$($TMUX show -gv exit-empty)" "off"
done
for v in on On YES 1; do
	$TMUX set -g exit-empty off
	$TMUX set -g exit-empty "$v" || fail "flag $v"
	want "flag $v" "$($TMUX show -gv exit-empty)" "on"
done
out=$($TMUX set -g exit-empty maybe 2>&1)
want "bad flag" "$out" "bad value: maybe"
want "flag kept" "$($TMUX show -gv exit-empty)" "on"

# A choice: no value goes between the first two values, and keeps a larger one.
want "choice default" "$($TMUX show -gv status)" "on"
$TMUX set -g status || fail "choice toggle"
want "choice off" "$($TMUX show -gv status)" "off"
$TMUX set -g status || fail "choice toggle again"
want "choice on" "$($TMUX show -gv status)" "on"
$TMUX set -g status 2 || fail "choice 2"
want "choice 2" "$($TMUX show -gv status)" "2"
$TMUX set -g status || fail "choice toggle at 2"
want "choice stays" "$($TMUX show -gv status)" "2"
out=$($TMUX set -g status nonsense 2>&1)
want "bad choice" "$out" "unknown value: nonsense"
want "choice kept" "$($TMUX show -gv status)" "2"
$TMUX set -gu status

# A number, a key and a colour.
out=$($TMUX set -g status-interval x 2>&1)
want "bad number" "$out" "value is invalid: x"
out=$($TMUX set -g status-interval -1 2>&1)
want "small number" "$out" "value is too small: -1"
out=$($TMUX set -g status-interval 99999999999 2>&1)
want "large number" "$out" "value is too large: 99999999999"
$TMUX set -g status-interval 30 || fail "number"
want "number" "$($TMUX show -gv status-interval)" "30"
out=$($TMUX set -g status-interval 2>&1)
want "empty number" "$out" "empty value"
out=$($TMUX set -g prefix nonsense 2>&1)
want "bad key" "$out" "bad key: nonsense"
$TMUX set -g prefix C-a || fail "key"
want "key" "$($TMUX show -gv prefix)" "C-a"
out=$($TMUX set -g status-fg nonsense 2>&1)
want "bad colour" "$out" "bad colour: nonsense"
$TMUX set -g status-fg red || fail "colour"
want "colour" "$($TMUX show -gv status-fg)" "red"

# A string with a check: a style, a colour, a pattern and a shell.
out=$($TMUX set -g status-style 'fg=nonsense' 2>&1)
want "bad style" "$out" "invalid style: fg=nonsense"
$TMUX set -g status-style 'fg=red' || fail "style"
want "style" "$($TMUX show -gv status-style)" "fg=red"
out=$($TMUX set -ga status-style 'bg=nonsense' 2>&1)
want "bad style add" "$out" "invalid style: fg=red,bg=nonsense"
want "style kept" "$($TMUX show -gv status-style)" "fg=red"
$TMUX set -ga status-style 'bg=blue' || fail "style add"
want "style add" "$($TMUX show -gv status-style)" "fg=red,bg=blue"
$TMUX set -g status-style '#{?x,fg=nonsense,}' || fail "style with a format"
out=$($TMUX set -g dark-theme-black nonsense 2>&1)
want "bad colour string" "$out" "invalid colour: nonsense"
out=$($TMUX set -s default-size 5 2>&1)
want "bad pattern" "$out" "value is invalid: 5"
$TMUX set -s default-size 100x30 || fail "pattern"
want "pattern" "$($TMUX show -sv default-size)" "100x30"
out=$($TMUX set -g default-shell nonsense 2>&1)
want "bad shell" "$out" "not a suitable shell: nonsense"
out=$($TMUX set -g default-shell /nonexistent/shell 2>&1)
want "missing shell" "$out" "not a suitable shell: /nonexistent/shell"
$TMUX set -g default-shell /bin/sh || fail "shell"
want "shell" "$($TMUX show -gv default-shell)" "/bin/sh"

# A user option needs a value; a name that is not an option is refused.
out=$($TMUX set -g @user 2>&1)
want "user empty" "$out" "empty value"
out=$($TMUX set -g no-such-option x 2>&1)
want "unknown" "$out" "invalid option: no-such-option"

$TMUX kill-server 2>/dev/null
exit 0
