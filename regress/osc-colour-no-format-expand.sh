#!/bin/sh

# Colours are expanded as formats when they come from an option that the user
# sets. A colour that a program in a pane sets with OSC 4, 10, 11, 12, 104,
# 110, 111 or 112 is never expanded: #{...} is not expanded and #(...) never
# runs a shell. A cursor colour option that is expanded without a client does
# not run a shell either.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
OUT=$DIR/out
mkdir "$OUT" || exit 1
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$DIR"; exit 1; }

# The pane writes OSC colour strings with format text in them, then a valid
# colour, then waits.
cat >"$DIR/pane.sh" <<EOF
printf '\033]4;1;#(touch $OUT/osc4)\007'
printf '\033]4;2;#{session_name}\007'
printf '\033]10;#(touch $OUT/osc10)\007'
printf '\033]11;#(touch $OUT/osc11)#{pane_title}\007'
printf '\033]12;#(touch $OUT/osc12)\007'
printf '\033]104;#(touch $OUT/osc104)\007'
printf '\033]110;#(touch $OUT/osc110)\007'
printf '\033]111;#(touch $OUT/osc111)\007'
printf '\033]112;#(touch $OUT/osc112)\007'
printf '\033]12;#{pane_id}\007'
printf '\033]10;rgb:ff/00/00\007'
sleep 100
EOF
$TMUX new -d -x40 -y10 "sh $DIR/pane.sh" || exit 1
sleep 1

out=$($TMUX display -p '#{pane_fg}')
[ "$out" = '#ff0000' ] || fail "pane_fg after the valid colour: '$out'"
out=$($TMUX display -p '#{pane_bg}')
[ "$out" = default ] || fail "pane_bg: '$out'"
out=$($TMUX display -p '#{cursor_colour}')
[ "$out" = none ] || fail "cursor_colour: '$out'"
out=$($TMUX capture-pane -p)
[ -z "$out" ] || fail "text in the pane: '$out'"
ls "$OUT" | grep -q . && fail "a shell command ran: $(ls "$OUT")"

# A colour option with #( is expanded without a shell where there is no client.
$TMUX set -g cursor-colour "#{?1,#(touch $OUT/option),}red" || exit 1
$TMUX new-window -d 'sleep 100' || exit 1
sleep 1
ls "$OUT" | grep -q . && fail "the cursor colour option ran a shell: $(ls "$OUT")"
out=$($TMUX display -p -t:1 '#{cursor_colour}')
[ "$out" = red ] || fail "cursor colour option: '$out'"

# A terminal that answers the colour queries of the client with format text
# (OSC 10, 11 and 4 replies): the text is not a colour and is not expanded.
if command -v socat >/dev/null; then
	$TMUX set -s theme detect || exit 1
	(sleep 1; printf '\033]10;#(touch %s/reply10)\033\\' "$OUT"; \
	    printf '\033]11;#{pane_id}#(touch %s/reply11)\033\\' "$OUT"; \
	    printf '\033]4;1;#(touch %s/reply4)\033\\' "$OUT"; sleep 2) |
	    socat - "EXEC:env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest attach,pty,setsid,ctty,rawer" \
	    >/dev/null 2>&1
	ls "$OUT" | grep -q . && fail "a reply of the terminal ran a shell: $(ls "$OUT")"
fi

$TMUX kill-server 2>/dev/null
rm -rf "$DIR"
exit 0
