#!/bin/sh
# usage: sh tools/bench-output.sh ROUNDS NAME=BIN...
# Speed test for the output path: server CPU milliseconds (utime + stime) to
# show an input in a pane. Eight inputs are made in a temp dir. Six are output
# of a program in a pane (plain, utf8, colour, sgr, alt, region). The seventh,
# layout, is a command file for source-file: a window with 8 panes, then 3000
# cycles of 6 commands that change the layout, resize the window and zoom a
# pane (about 0.5-1 s of server CPU). The eighth, cmds, is also a command file:
# a window with 4 panes, then 8000 cycles of 6 commands that do little work (set
# and unset an option, if-shell with a command list, select the next pane,
# rename the window, has-session), so the cost of the parser, the queue and
# the target search shows (about 0.5-1 s of server CPU). Each input runs with
# no client attached (INPUT) and with one attached client (INPUT+client).
# The inputs run on tmux 3.8 too, with the same results.
# The client's terminal is a pane of the tmux binary BENCH_HOST (default: tmux
# in PATH) on its own socket; its speed changes the result, so compare only
# runs with the same host. BENCH_HOST= (empty) skips the client inputs.
# Each round runs every BIN in turn (interleaved), so a change of machine load
# hits all binaries alike, and each round starts with the next BIN, so no BIN
# always runs last. Prints "NAME INPUT MS" per run, then one
# "MEDIAN NAME INPUT MS" line per NAME and INPUT. Linux only (/proc).
# Example: sh tools/bench-output.sh 3 old=/usr/bin/tmux new=target/release/retmux
[ -d /proc/self ] || { echo "bench-output: needs /proc (Linux only)" >&2; exit 1; }
N=${1:?usage: bench-output.sh ROUNDS NAME=BIN...}; shift
[ $# -gt 0 ] || { echo "bench-output: no NAME=BIN given" >&2; exit 1; }
for nb in "$@"; do
	[ -x "${nb#*=}" ] || { echo "bench-output: ${nb#*=} is not executable" >&2; exit 1; }
done

# The socket dir must be short: a Unix socket path is at most 108 bytes.
D=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/retmux-bench.XXXXXX") || exit 1
trap '[ -n "$T" ] && $T kill-server 2>/dev/null; [ -n "$H" ] && $H kill-server 2>/dev/null; rm -rf "$D"' EXIT
trap 'exit 130' INT TERM
export TMUX_TMPDIR=$D
unset TMUX
HZ=$(getconf CLK_TCK)

HOST=${BENCH_HOST-$(command -v tmux)}
MODES="none client"
if [ -z "$HOST" ]; then
	echo "bench-output: no BENCH_HOST and no tmux in PATH: client inputs skipped" >&2
	MODES=none
elif [ ! -x "$HOST" ]; then
	echo "bench-output: BENCH_HOST $HOST is not executable" >&2
	exit 1
fi
H=

seq 1 3000000 > "$D/plain"
awk 'BEGIN { for (i = 0; i < 300000; i++)
	printf "%06d bold é ü 漢字 bg é ü 漢字 é ü 漢字 some plain text here\n", i }' > "$D/utf8"
awk 'BEGIN { for (i = 0; i < 300000; i++)
	printf "\033[3%dm%06d \033[1mbold\033[0m é ü 漢字 \033[48;5;%dmbg\033[0m some plain text here\n", i % 8, i, i % 256 }' > "$D/colour"
awk 'BEGIN { for (i = 0; i < 300000; i++)
	printf "\033[3%dm%06d \033[1mbold\033[0m e u xx \033[48;5;%dmbg\033[0m some plain text here\n", i % 8, i, i % 256 }' > "$D/sgr"
{ printf '\033[?1049h'; seq 1 3000000; } > "$D/alt"
{ printf '\033[1;20r'; seq 1 3000000; } > "$D/region"
awk 'BEGIN {
	for (i = 0; i < 7; i++) { print "split-window -d \"sleep 1000\""; print "select-layout tiled" }
	for (i = 0; i < 3000; i++) {
		print "select-layout tiled"
		print "resize-window -x 100 -y 30"
		print "select-layout main-vertical"
		print "resize-window -x 160 -y 50"
		print "resize-pane -Z"
		print "resize-pane -Z"
	}
}' > "$D/layout"
awk 'BEGIN {
	for (i = 0; i < 3; i++) print "split-window -d \"sleep 1000\""
	for (i = 0; i < 8000; i++) {
		print "set -g @b 1"
		print "set -gu @b"
		print "if -F 1 { set -g @c 1 }"
		print "select-pane -t :.+"
		print "rename-window -t :. x"
		print "has-session"
	}
}' > "$D/cmds"

ticks() { sed 's/.*) //' /proc/$1/stat | awk '{print $12 + $13}'; }

# bench_one NAME BIN MODE: print "NAME INPUT MS" for each input; MODE client
# attaches one client first and adds "+client" to the input names.
bench_one() {
	T="$2 -f/dev/null -Lretmux-bench"
	$T new -d -x120 -y40 'sleep 1000' \; set -g history-limit 100000 || { echo "bench-output: $2 failed to start" >&2; exit 1; }
	P=$($T display -p '#{pid}')
	sfx=
	if [ "$3" = client ]; then
		sfx=+client
		H="$HOST -f/dev/null -Lretmux-bench-host"
		$H new -d -x120 -y40 "env -u TMUX TERM=xterm-256color $T attach" || { echo "bench-output: host $HOST failed to start" >&2; exit 1; }
		HP=$($H display -p '#{pid}')
		n=0
		until [ -n "$($T list-clients 2>/dev/null)" ]; do
			n=$((n + 1))
			[ $n -le 100 ] || { echo "bench-output: client of $1 did not attach" >&2; exit 1; }
			sleep 0.05
		done
	fi
	for f in plain utf8 colour sgr alt region layout cmds; do
		t0=$(ticks $P)
		if [ $f = layout ] || [ $f = cmds ]; then
			# The commands act on the current window, the new one.
			$T new-window "sleep 1000" || exit 1
			err=$($T source-file "$D/$f" 2>&1)
			[ -z "$err" ] || { echo "bench-output: $f of $1 failed: $err" >&2; exit 1; }
			if [ $f = layout ]; then
				[ "$($T list-panes | wc -l)" -eq 8 ] || { echo "bench-output: layout of $1 has not 8 panes" >&2; exit 1; }
			else
				# The window name, the active pane (8000 steps in 4 panes), the
				# option and the number of panes.
				got=$($T display -p '#{window_name} #{pane_index} #{@c} #{window_panes}')
				[ "$got" = "x 0 1 4" ] || { echo "bench-output: cmds of $1 gives '$got'" >&2; exit 1; }
			fi
		else
			$T new-window "cat $D/$f; $T wait-for -S w; sleep 1000"
			$T wait-for w || exit 1
		fi
		a=$(ticks $P); sleep 0.3; b=$(ticks $P)
		while [ "$a" != "$b" ]; do a=$b; sleep 0.3; b=$(ticks $P); done
		[ -n "$t0" ] && [ -n "$b" ] || { echo "bench-output: server of $1 is gone" >&2; exit 1; }
		echo "$1 $f$sfx $(((b - t0) * 1000 / HZ))" | tee -a "$D/results"
	done
	$T kill-server
	while kill -0 $P 2>/dev/null; do sleep 0.05; done
	if [ -n "$H" ]; then
		$H kill-server 2>/dev/null
		while kill -0 $HP 2>/dev/null; do sleep 0.05; done
		H=
	fi
}

i=0
while [ $i -lt $N ]; do
	for nb in "$@"; do
		for m in $MODES; do
			bench_one "${nb%%=*}" "${nb#*=}" $m
		done
	done
	# A binary that runs later in a round can be slower (the CPU heats up),
	# so each round starts with the next binary.
	first=$1; shift; set -- "$@" "$first"
	i=$((i + 1))
done
nm=$(echo $MODES | wc -w)
[ "$(wc -l < "$D/results")" -eq $((N * $# * 8 * nm)) ] || { echo "bench-output: missing results" >&2; exit 1; }

# Median per NAME and INPUT (mean of the two middle values for an even count).
sort -k1,1 -k2,2 -k3,3n "$D/results" | awk '
	{ k = $1 " " $2; if (k != last) { flush(); last = k; n = 0 } v[n++] = $3 }
	function flush() { if (n) print "MEDIAN", last, (n % 2 ? v[(n - 1) / 2] : (v[n / 2 - 1] + v[n / 2]) / 2) }
	END { flush() }'
