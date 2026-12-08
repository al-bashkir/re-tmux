#!/bin/sh
# usage: sh tools/regress-limit.sh SECS SCRIPT
# Run SCRIPT with sh in the foreground (as make runs it) and give its exit
# status. If it runs more than SECS seconds: print a snapshot of the processes
# (state, wait channel, signal masks, open files, stacks), end the process tree
# of SCRIPT, print "SCRIPT: TIMEOUT after SECS s" and exit 124. The snapshot is
# for a hang that shows only in CI. Servers that the script started are not in
# its tree and stay; the next script ends them.
if [ "$1" = --watch ]; then
	# The watchdog ($$ is its own PID here). PARENT runs SCRIPT and ends this
	# watchdog when SCRIPT ends in time.
	PARENT=$2 SECS=$3 NAME=$4 FLAG=$5
	# The sleep must not outlive this watchdog.
	trap 'kill $sp 2>/dev/null; exit 0' TERM
	sleep "$SECS" &
	sp=$!
	wait $sp
	: > "$FLAG"
	# "pid ppid comm" of all processes; the tree of PARENT without this
	# watchdog. On a GitHub runner also the retmux servers, clients and panes:
	# on a desktop these can be the user's own.
	ps -eo pid=,ppid=,comm= > "$FLAG.ps"
	tree=$(awk -v p="$PARENT" -v me=$$ '
		{ pp[$1] = $2 }
		END {
			in_[p] = 1
			do { n = 0; for (c in pp) if (!(c in in_) && (pp[c] in in_)) { in_[c] = 1; n++ } } while (n)
			for (c in in_) if (c != p && c != me && pp[c] != me) print c
		}' "$FLAG.ps")
	show=
	if [ -n "$GITHUB_ACTIONS" ]; then
		show=$(awk '$3 ~ /^(tmux|retmux)/ { m[$1] = 1 } { pp[$1] = $2 }
			END { for (c in pp) if ((c in m) || (pp[c] in m)) print c }' "$FLAG.ps")
	fi
	echo "=== $NAME: snapshot after $SECS s"
	ps -eo pid,ppid,pgid,sid,stat,wchan:32,etime,args | cut -c1-200
	for p in $(printf '%s\n' $tree $show | sort -un); do
		echo "--- pid $p: $(tr '\0' ' ' < /proc/$p/cmdline 2>/dev/null | cut -c1-200)"
		grep -E '^(State|SigBlk|SigIgn|SigCgt)' /proc/$p/status 2>/dev/null
		ls -l /proc/$p/fd 2>/dev/null | sed 1d
		if [ -n "$GITHUB_ACTIONS" ]; then
			# The runner has sudo without a password, and needs it for ptrace.
			sudo -n cat /proc/$p/stack 2>/dev/null
			sudo -n eu-stack -p "$p" 2>&1 | head -80
		elif command -v eu-stack > /dev/null; then
			eu-stack -p "$p" 2>&1 | head -80
		fi
	done
	echo "=== end of snapshot"
	for p in $tree; do kill -KILL "$p" 2>/dev/null; done
	exit 0
fi

SECS=${1:?usage: regress-limit.sh SECS SCRIPT}
SCRIPT=${2:?usage: regress-limit.sh SECS SCRIPT}
D=$(mktemp -d) || exit 2
sh "$0" --watch $$ "$SECS" "$SCRIPT" "$D/timeout" &
WD=$!
sh "$SCRIPT"
rc=$?
if [ -e "$D/timeout" ]; then
	wait $WD
	rm -rf "$D"
	echo "$SCRIPT: TIMEOUT after $SECS s"
	exit 124
fi
kill $WD 2>/dev/null
wait $WD 2>/dev/null
rm -rf "$D"
exit $rc
