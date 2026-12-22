#!/bin/sh

# Fails on tmux 3.8 on purpose: it has other widths and other emoji modifier bases.
#
# A skin tone modifier joins an emoji modifier base and no other character, and
# some pictographs are one cell wide without a variation selector.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

DIR=$(mktemp -d) || exit 1
trap '$TMUX kill-server 2>/dev/null; rm -f "$DIR/app.pl" "$DIR/want" "$DIR/got"; rmdir "$DIR"' 0 1 15
stop_server $TMUX

# The program prints the lines, "want" gets what the pane must show then.
#
# A line "base, tone, X, # at the third column": the # takes the place of the X
# if the tone joined the base.
# A line "character, X, # at the second column": the # takes the place of the X
# if the character is one cell wide, else it breaks the character.
cat >"$DIR/app.pl" <<'EOF'
use strict;
use warnings;
my $want = shift;
binmode STDOUT, ':encoding(UTF-8)';
open my $w, '>:encoding(UTF-8)', $want or die;
my $tone = chr 0x1F3FD;
my @join = (0x1F385, 0x1F3C2 .. 0x1F3C4, 0x1F3C7, 0x1F3CA, 0x1F442, 0x1F443,
    0x1F446 .. 0x1F44A, 0x1F46A .. 0x1F46D, 0x1F46F, 0x1F48F, 0x1F491,
    0x1F6A3, 0x1F6C0, 0x1F6CC, 0x1F90C, 0x1F90F, 0x1F918 .. 0x1F91F,
    0x1F930 .. 0x1F936, 0x1F93C, 0x1F977, 0x1F9BB, 0x1FAC3 .. 0x1FAC5,
    0x1FAF0 .. 0x1FAFA);
my @two = (0x1F46A, 0x1F46F, 0x1F93C, 0x1FAF9, 0x1FAFA);
my @one = (0x1F3CB, 0x1F3CC, 0x1F574, 0x1F575, 0x1F590);
my @lines;
push @lines, [chr($_) . $tone . "X\e[3G#", chr($_) . $tone . "#"] for @join;
push @lines, [chr($_) . "X\e[2G#", " #X"] for @two;
push @lines, [chr($_) . "X\e[2G#", chr($_) . "#"] for @one;
# No modifier bases any more: the tone stays a character of its own.
push @lines, [chr($_) . $tone . "X\e[3G#", chr($_) . "# X"]
    for (0x1F9DE, 0x1F9DF);
for (@lines) {
	print "$_->[0]\n";
	print $w "$_->[1]\n";
}
close $w;
$| = 1;
print "\e]2;done\a";
sleep 30;
EOF

$TMUX new-session -d -x10 -y90 "perl $DIR/app.pl $DIR/want" || exit 1
i=0
while [ "$($TMUX display-message -p '#{pane_title}')" != done ]; do
	i=$((i + 1))
	[ $i -le 100 ] || { echo "the program did not finish" >&2; exit 1; }
	sleep 0.1
done
$TMUX capture-pane -p -S0 -E "$(($(wc -l <"$DIR/want") - 1))" >"$DIR/got" || exit 1
diff "$DIR/want" "$DIR/got" >&2 || exit 1
exit 0
