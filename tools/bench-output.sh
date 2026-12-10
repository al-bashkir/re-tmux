#!/bin/sh
# usage: sh tools/bench-output.sh ROUNDS NAME=BIN...
# Speed test for the output path: server CPU milliseconds (utime + stime) to
# show an input in a pane. Twelve inputs are made in a temp dir. Six are output
# of a program in a pane (plain, utf8, colour, sgr, alt, region). The seventh,
# layout, is a command file for source-file: a window with 8 panes, then 3000
# cycles of 6 commands that change the layout, resize the window and zoom a
# pane (about 0.5-1 s of server CPU). The eighth, cmds, is also a command file:
# a window with 4 panes, then 8000 cycles of 6 commands that do little work (set
# and unset an option, if-shell with a command list, select the next pane,
# rename the window, has-session), so the cost of the parser, the queue and
# the target search shows (about 0.5-1 s of server CPU). The ninth, fmts, is a
# command file too: a window with 4 panes, then 3000 cycles of 4 commands that
# expand formats (the status line, the window and pane loops, truncation,
# substitution, arithmetic) into options, so the format engine shows with no
# drawing. The tenth, title, is output of a program that sets the pane title
# (OSC 2) on every line, in a window with pane-border-status top: with a client
# each title redraws the pane border and the status line. The eleventh, copy,
# fills 100000 lines of history (not counted), then runs 20 times a copy-mode
# search that finds nothing, so the search loop of copy mode shows. Each of
# these runs with no client attached (INPUT) and with one attached client
# (INPUT+client).
# The twelfth, ctl, runs with no other client: a control client (-C) is attached
# through a pipe, while a pane prints the utf8 input. It measures the output
# path of a control client. Its stdin is a fifo that stays open, and its stdout
# goes to a pipe (epoll cannot watch /dev/null) with a reader that only counts
# the bytes. At the end the count must be at least the size of the input, so a
# control client that did not get all the output stops the run. It has no
# +client form.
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
# The end check of fmts reads @h and @i: a fixed title and window name make
# them the same on every binary.
awk 'BEGIN {
	print "select-pane -T abcdefghijklmnop"
	print "rename-window banana"
	for (i = 0; i < 3; i++) print "split-window -d \"sleep 1000\""
	for (i = 0; i < 3000; i++) {
		print "set -gF @f \"#{E:status-format[0]}\""
		print "set -gF @g \"#{W:#{window_index}:#{window_name}#{window_flags} }\""
		print "set -gF @h \"#{P:#{pane_index}#{?pane_active,*,} }\""
		print "set -gF @i \"#{=/10/...:pane_title}#{s/a/b/:window_name}#{e|+:1,2}#{n:window_name}\""
	}
}' > "$D/fmts"
awk 'BEGIN { for (i = 0; i < 100000; i++)
	printf "\033]2;title %06d\033\\ some plain text here %d\n", i, i }' > "$D/title"
seq 1 100000 > "$D/hist"
# @n counts the cycles, so the end check sees that every one ran.
awk 'BEGIN {
	print "set -g @n 0"
	for (i = 0; i < 20; i++) {
		print "copy-mode"
		print "send -X search-backward zzz"
		print "send -X cancel"
		print "set -gF @n \"#{e|+:#{@n},1}\""
	}
}' > "$D/copy"

ticks() { sed 's/.*) //' /proc/$1/stat | awk '{print $12 + $13}'; }

# quiet: wait until the server P uses no CPU for 0.3 s; b is its ticks then.
quiet() {
	a=$(ticks $P); sleep 0.3; b=$(ticks $P)
	while [ "$a" != "$b" ]; do a=$b; sleep 0.3; b=$(ticks $P); done
}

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
	cpid=
	for f in plain utf8 colour sgr alt region layout cmds fmts title copy ctl; do
		[ $f = ctl ] && [ "$3" = client ] && continue
		t0=$(ticks $P)
		if [ $f = layout ] || [ $f = cmds ] || [ $f = fmts ]; then
			# The commands act on the current window, the new one.
			$T new-window "sleep 1000" || exit 1
			err=$($T source-file "$D/$f" 2>&1)
			[ -z "$err" ] || { echo "bench-output: $f of $1 failed: $err" >&2; exit 1; }
			if [ $f = layout ]; then
				[ "$($T list-panes | wc -l)" -eq 8 ] || { echo "bench-output: layout of $1 has not 8 panes" >&2; exit 1; }
			elif [ $f = cmds ]; then
				# The window name, the active pane (8000 steps in 4 panes), the
				# option and the number of panes.
				got=$($T display -p '#{window_name} #{pane_index} #{@c} #{window_panes}')
				[ "$got" = "x 0 1 4" ] || { echo "bench-output: cmds of $1 gives '$got'" >&2; exit 1; }
			else
				# The panes in loop order (a split goes after pane 0), the
				# truncated title, the substituted name, the sum and the length.
				got=$($T display -p '[#{@h}] [#{@i}]')
				[ "$got" = "[0* 3 2 1 ] [abcdefghij...bbnbnb36]" ] || { echo "bench-output: fmts of $1 gives '$got'" >&2; exit 1; }
			fi
		elif [ $f = title ]; then
			# The pane waits for the channel g: the border status must be on
			# before its output starts.
			$T new-window "$T wait-for g; cat $D/title; $T wait-for -S w; sleep 1000"
			$T set -w pane-border-status top || exit 1
			$T wait-for -S g
			$T wait-for w || exit 1
			quiet
			# The last title, and the border status of the window.
			got=$($T display -p '#{pane_title} #{pane-border-status}')
			[ "$got" = "title 099999 top" ] || { echo "bench-output: title of $1 gives '$got'" >&2; exit 1; }
		elif [ $f = copy ]; then
			$T new-window "cat $D/hist; $T wait-for -S w; sleep 1000"
			$T wait-for w || exit 1
			# The fill is not counted.
			quiet
			t0=$b
			err=$($T source-file "$D/copy" 2>&1)
			[ -z "$err" ] || { echo "bench-output: $f of $1 failed: $err" >&2; exit 1; }
			quiet
			# 20 cycles ran and left copy mode; a search that has a match works.
			got=$($T display -p '#{pane_in_mode} #{@n}')
			[ "$got" = "0 20" ] || { echo "bench-output: copy of $1 gives '$got'" >&2; exit 1; }
			$T copy-mode && $T send -X search-backward 5000 || exit 1
			got=$($T display -p '#{pane_in_mode} #{search_present} #{search_match}')
			$T send -X cancel
			[ "$got" = "1 1 5000" ] || { echo "bench-output: copy search of $1 gives '$got'" >&2; exit 1; }
		elif [ $f = ctl ]; then
			# <> opens the fifo for read and write, so the open does not wait
			# and the control client never reads an end of file.
			mkfifo "$D/ctl.in" || exit 1
			{ $T -C attach <> "$D/ctl.in" | wc -c > "$D/ctl.count"; } &
			cpid=$!
			n=0
			until [ -n "$($T list-clients 2>/dev/null)" ]; do
				n=$((n + 1))
				[ $n -le 100 ] || { echo "bench-output: control client of $1 did not attach" >&2; exit 1; }
				sleep 0.05
			done
			# The attach is not counted.
			quiet
			t0=$b
			$T new-window "cat $D/utf8; $T wait-for -S w; sleep 1000"
			$T wait-for w || exit 1
		else
			$T new-window "cat $D/$f; $T wait-for -S w; sleep 1000"
			$T wait-for w || exit 1
		fi
		quiet
		[ -n "$t0" ] && [ -n "$b" ] || { echo "bench-output: server of $1 is gone" >&2; exit 1; }
		echo "$1 $f$sfx $(((b - t0) * 1000 / HZ))" | tee -a "$D/results"
	done
	$T kill-server
	while kill -0 $P 2>/dev/null; do sleep 0.05; done
	if [ -n "$cpid" ]; then
		# The control client ends with the server, and its reader writes the count.
		wait $cpid
		got=$(cat "$D/ctl.count")
		[ "${got:-0}" -ge "$(wc -c < "$D/utf8")" ] || { echo "bench-output: control client of $1 got only '$got' bytes" >&2; exit 1; }
		rm -f "$D/ctl.in" "$D/ctl.count"
	fi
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
[ "$(wc -l < "$D/results")" -eq $((N * $# * (11 * nm + 1))) ] || { echo "bench-output: missing results" >&2; exit 1; }

# Median per NAME and INPUT (mean of the two middle values for an even count).
sort -k1,1 -k2,2 -k3,3n "$D/results" | awk '
	{ k = $1 " " $2; if (k != last) { flush(); last = k; n = 0 } v[n++] = $3 }
	function flush() { if (n) print "MEDIAN", last, (n % 2 ? v[(n - 1) / 2] : (v[n / 2 - 1] + v[n / 2]) / 2) }
	END { flush() }'
