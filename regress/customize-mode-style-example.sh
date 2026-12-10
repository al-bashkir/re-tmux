#!/bin/sh

# The preview of a style option or of a colour option in customize-mode ends with a line "This is
# a style option: EXAMPLE" (or "colour"): the word is drawn with the style that the option gives,
# after its formats are expanded. Look at the colours and the attributes that the line has on the
# screen of an attached client, as escape sequences, with the exact text that the line gets.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -Ltest -f/dev/null"
OUTER="$TEST_TMUX -Ltest2 -f/dev/null"

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

ESC=$(printf '\033')

# example: the line of the outer pane with the example, from "This is a" to the first change of
# the style after the word EXAMPLE, as `cat -v` shows it (empty if there is none).
example()
{
	$OUTER capture-pane -p -e -t a:0 |
	    sed -n "s/.*\\(This is a [a-z]* option: .*EXAMPLE${ESC}\\[[0-9]*m\\).*/\\1/p" |
	    cat -v
}

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 80 -y 24 -s t cat || exit 1
$INNER set-option -g status off || exit 1
$INNER set-option -s terminal-features 'xterm-256color:RGB' || exit 1
$OUTER new-session -d -x 80 -y 24 -s a \
    "exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
$OUTER set-option -g status off || exit 1
i=0
while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done

status=0

# t OPTION VALUE WANT: set the window option, open customize-mode on it (the item is in the
# list "Window & Pane Options", the third line), and wait until the example line is on the screen
# of the client (at most 10 s). WANT is the line as `cat -v` shows it.
t()
{
	$INNER set-option -w -t t:0 "$1" "$2" || fail "$1: set-option failed"
	$INNER customize-mode -t t:0 -f "#{==:#{option_name},$1}" ||
	    fail "$1: customize-mode failed"
	i=0
	while [ "$($INNER display-message -p -t t:0 '#{pane_in_mode}')" != 1 ]; do
		i=$((i + 1))
		[ $i -lt 200 ] || fail "$1: customize-mode did not start"
		sleep 0.05
	done
	$INNER send-keys -t t:0 Down Down Right Down || fail "$1: send-keys failed"
	i=0
	got=
	while [ $i -lt 100 ]; do
		got=$(example)
		[ -n "$got" ] && break
		i=$((i + 1))
		sleep 0.1
	done
	if [ "$got" != "$3" ]; then
		echo "$1=$2: got '$got', want '$3'" >&2
		status=1
	fi
	$INNER send-keys -t t:0 q || fail "$1: send-keys q failed"
	i=0
	while [ -n "$(example)" ]; do
		i=$((i + 1))
		[ $i -lt 100 ] || fail "$1: the example is still on the screen"
		sleep 0.1
	done
}

# Colours of the 8, 256 and RGB forms, bold, and a colour for the background.
t mode-style 'fg=red,bg=blue,bold' \
    'This is a style option: ^[[1m^[[31m^[[44mEXAMPLE^[[0m'
# Attributes, a colour of the 256 colours and an RGB one for the background.
t mode-style 'fg=colour196,bg=#112233,italics,underscore,dim' \
    'This is a style option: ^[[2;3;4m^[[38;5;196m^[[48;2;17;34;51mEXAMPLE^[[0m'
# The formats in the style are expanded for the pane that is the target.
t mode-style 'fg=#{?pane_active,yellow,green},reverse,blink' \
    'This is a style option: ^[[5;7m^[[33mEXAMPLE^[[0m'
# A colour option: the name, the 256 colours, RGB and a bright colour.
t clock-mode-colour red 'This is a colour option: ^[[31mEXAMPLE^[[39m'
t clock-mode-colour colour33 'This is a colour option: ^[[38;5;33mEXAMPLE^[[39m'
t clock-mode-colour '#aabbcc' 'This is a colour option: ^[[38;2;170;187;204mEXAMPLE^[[39m'
t clock-mode-colour brightcyan 'This is a colour option: ^[[96mEXAMPLE^[[39m'

exit $status
