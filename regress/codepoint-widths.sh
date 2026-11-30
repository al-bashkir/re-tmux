#!/bin/sh

# The codepoint-widths server option overrides the width of single Unicode
# codepoints (a character or U+hex, then =0, =1 or =2). Bad entries are
# ignored, and unsetting the option brings back the default widths.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g @greek 'αβγδ' || exit 1
$TMUX set -g @hand '☝' || exit 1
width() { $TMUX display -p "#{w:@$1}"; }

[ "$(width greek)" = 4 ] || { echo "default greek: $(width greek)"; exit 1; }
# U+261D is wide in the default list.
[ "$(width hand)" = 2 ] || { echo "default hand: $(width hand)"; exit 1; }

# A character and a U+ number.
$TMUX set -g codepoint-widths 'α=2' || exit 1
[ "$(width greek)" = 5 ] || { echo "char: $(width greek)"; exit 1; }
$TMUX set -ag codepoint-widths 'U+03B2=2' || exit 1
[ "$(width greek)" = 6 ] || { echo "U+: $(width greek)"; exit 1; }
$TMUX set -ag codepoint-widths 'U+03b3=0' || exit 1
[ "$(width greek)" = 5 ] || { echo "zero: $(width greek)"; exit 1; }

# An entry overrides a default one.
$TMUX set -ag codepoint-widths 'U+261D=1' || exit 1
[ "$(width hand)" = 1 ] || { echo "default override: $(width hand)"; exit 1; }

# A range: U+hex-U+hex.
$TMUX set -g codepoint-widths 'U+3B1-U+3B4=2' || exit 1
[ "$(width greek)" = 8 ] || { echo "range: $(width greek)"; exit 1; }
# A range that ends before it starts is ignored.
$TMUX set -g codepoint-widths 'U+3B4-U+3B1=2' || exit 1
[ "$(width greek)" = 4 ] || { echo "backwards range: $(width greek)"; exit 1; }

# Bad entries are ignored.
$TMUX set -g codepoint-widths 'δ=3' || exit 1
$TMUX set -ag codepoint-widths 'U+=2' || exit 1
$TMUX set -ag codepoint-widths 'U+0=2' || exit 1
$TMUX set -ag codepoint-widths 'U+110000x=2' || exit 1
$TMUX set -ag codepoint-widths 'αβ=2' || exit 1
$TMUX set -ag codepoint-widths 'δ' || exit 1
$TMUX set -ag codepoint-widths '=2' || exit 1
[ "$(width greek)" = 4 ] || { echo "bad entries: $(width greek)"; exit 1; }
[ "$($TMUX display -p alive)" = alive ] || exit 1

$TMUX set -gu codepoint-widths || exit 1
[ "$(width hand)" = 2 ] || { echo "unset: $(width hand)"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
