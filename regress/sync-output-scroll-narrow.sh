#!/bin/sh

# Fails on tmux 3.8 on purpose: it ends the synchronized update before a redraw that it defers.
#
# A program that erases its last lines and writes them again with one line more (as the progress
# bars of dnf do) scrolls its pane. On a terminal that cannot scroll a part of a line, a pane that
# is not the width of the terminal is drawn again after the scroll. The erase and the lines that
# replace it must be in one synchronized update, or the terminal shows the pane with the lines
# erased and the pane flickers. The pane is beside another pane, then beside the agents sidebar.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

DIR=$(mktemp -d) || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$DIR/bytes" "$DIR/go" "$DIR/app.pl" "$DIR/check.pl"
	rmdir "$DIR"
}
fail() { echo "$1" >&2; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

# The program: each frame is one write, smaller than one read of a pty.
cat >"$DIR/app.pl" <<'PERL'
use strict;
use warnings;

my $go = shift;
$| = 1;
print "OLD $_\r\n" for 1 .. 30;
print "READY";
select undef, undef, undef, 0.02 while !-e $go;
for my $frame (1 .. 10) {
	my $out = ($frame == 1 ? "\r" : "\e[8A\r") . "\e[J";
	$out .= "DONE $frame\r\n";
	$out .= "BAR $_ FRAME $frame\r\n" for 1 .. 8;
	$out .= "TOTAL_${frame}_";
	syswrite STDOUT, $out;
	select undef, undef, undef, 0.1;
}
sleep 100;
PERL

# Each synchronized update that erases must have the last line of the frame, and nothing is erased
# outside an update.
cat >"$DIR/check.pl" <<'PERL'
use strict;
use warnings;

my $path = shift;
open my $fh, '<:raw', $path or die "$path: $!\n";
local $/;
my $bytes = <$fh>;
my $erase = qr/\e\[[0-2]?[JK]/;
my ($updates, $bad) = (0, 0);
while ($bytes =~ /\e\[\?2026h(.*?)\e\[\?2026l/gs) {
	my $update = $1;
	next unless $update =~ $erase;
	$updates++;
	$bad++ unless $update =~ /TOTAL_\d+_/;
}
$bytes =~ s/\e\[\?2026h.*?\e\[\?2026l//gs;
die "no synchronized update erases\n" unless $updates;
die "$bad of $updates updates show the erased lines\n" if $bad;
die "an erase is outside a synchronized update\n" if $bytes =~ $erase;
PERL

# check NAME COMMAND: run the program in a pane that the command made narrow.
check() {
	rm -f "$DIR/go"
	$TMUX new -d -x80 -y24 "perl '$DIR/app.pl' '$DIR/go'" || fail "$1: new failed"
	$TMUX set -g status off || fail "$1: set status failed"
	$TMUX set -as terminal-features '*:sync' || fail "$1: set terminal-features failed"
	$TMUX2 new -d -x80 -y24 "$TEST_TMUX -f/dev/null -Ltest attach" || fail "$1: outer new failed"
	$TMUX2 set -g status off || fail "$1: outer set failed"
	wait_until "$1: no client with sync" \
		"$TMUX lsc -F '#{client_termfeatures}' 2>/dev/null | grep -q sync"
	eval "$2" || fail "$1: the command failed"
	wait_until "$1: the pane is not narrow" \
		"$TMUX2 capture-pane -p | grep -q '│.*READY'"

	$TMUX2 pipe-pane -O "cat >'$DIR/bytes'" || fail "$1: pipe-pane failed"
	wait_until "$1: no pipe" "[ -e '$DIR/bytes' ]"
	: >"$DIR/go"
	wait_until "$1: the last frame is missing" "grep -q TOTAL_10_ '$DIR/bytes'"
	$TMUX2 pipe-pane || fail "$1: pipe-pane stop failed"

	got=$(perl "$DIR/check.pl" "$DIR/bytes" 2>&1) || fail "$1: $got"
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$DIR/bytes"
}

stop_server $TMUX2
stop_server $TMUX

check "split" "$TMUX split-window -dhb -l20 'sleep 100'"
# retmux only: tmux 3.8 stops at the check above.
check "sidebar" "$TMUX2 send-keys C-b a"

cleanup
exit 0
