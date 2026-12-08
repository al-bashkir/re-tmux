#!/bin/sh
# usage: sh tools/regress-suite.sh BIN [REGRESS_DIR]
# Run every *.sh of REGRESS_DIR (default: regress/ of the repo) against a COPY
# of BIN, so a build during the run does not change the binary. Each script
# runs with an empty environment, its own socket dir and SHELL=/bin/sh, so the
# login shell and the tmux of the user do not matter. Linux only (/proc).
# Prints "NAME.sh rc=N" for each script, then SUMMARY pass/total, then FAIL,
# CORE, PANICFILE and PANICLOG lines. Exit status is 0 only if every script
# passed and no core dump or panic was found. On a problem the logs stay in
# the work dir (its path is printed on the LOGS line).
BIN=${1:?usage: regress-suite.sh BIN [REGRESS_DIR]}
SRC=${2:-$(dirname "$0")/../regress}
[ -x "$BIN" ] || { echo "regress-suite: $BIN is not executable" >&2; exit 2; }
[ -d "$SRC" ] || { echo "regress-suite: $SRC is not a directory" >&2; exit 2; }
[ -d /proc/self ] || { echo "regress-suite: needs /proc (Linux only)" >&2; exit 2; }

W=$(mktemp -d) || exit 2
# The socket dir must be short: a Unix socket path is at most 108 bytes.
T=$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/retmux-suite.XXXXXX") || exit 2
TAG=suite.$$.$(date +%s)
mkdir "$W/bin" "$W/logs" "$W/regress" "$W/home" || exit 2
cp "$BIN" "$W/bin/retmux" || exit 2
cp -r "$SRC"/. "$W/regress"/ || exit 2
# Scripts read files of the repo as ../contrib (the agent hooks), as in the repo.
cp -r "$(dirname "$0")/../contrib" "$W/contrib" || exit 2
# Panic files left in the source dir by earlier runs are not results of this run.
find "$W/regress" -name '*panic*.txt' -delete
# Scripts that clear the environment must keep the private socket dir.
for f in $(grep -l 'env -i ' "$W"/regress/*.sh); do
	sed -i 's/env -i /env -i TMUX_TMPDIR=$TMUX_TMPDIR RUN_SUITE=$RUN_SUITE /g' "$f"
done

# Every process a script starts carries RUN_SUITE=TAG (servers, clients,
# background loops): reap by that marker, never by name.
marked() { grep -lsz "^RUN_SUITE=$TAG\$" /proc/[0-9]*/environ | cut -d/ -f3; }
reap() {
	for p in $(marked); do kill -TERM "$p" 2>/dev/null; done
	sleep 0.3
	for p in $(marked); do kill -KILL "$p" 2>/dev/null; done
}

# On Ctrl-C or TERM: end the servers of the run and remove the work dirs.
trap 'reap; cd /; rm -rf "$T" "$W"; exit 130' INT TERM

OUT=$W/result.txt
: > "$OUT"
cd "$W/regress" || exit 2
for f in *.sh; do
	t0=$(date +%s)
	# Run in the background and wait: a trap runs at once during "wait", but
	# only after the end of a foreground command.
	timeout 240 env -i HOME="$W/home" PATH=/bin:/usr/bin TERM=xterm-256color SHELL=/bin/sh \
		TMUX_TMPDIR="$T" RUN_SUITE="$TAG" TEST_TMUX="$W/bin/retmux" sh "$f" > "$W/logs/${f%.sh}.log" 2>&1 &
	wait $!
	rc=$?
	reap
	line="$f rc=$rc"
	for c in $(coredumpctl list --since "@$t0" --no-legend -q 2>/dev/null | grep "$W/bin" | awk '{print $5}'); do
		line="$line CORE(pid $c)"
	done
	echo "$line" | tee -a "$OUT"
done

pass=$(grep -c ' rc=0$' "$OUT"); total=$(wc -l < "$OUT")
bad=$(grep -v ' rc=0$' "$OUT")
cores=$(grep 'CORE' "$OUT")
pfiles=$(find "$W/regress" -name '*panic*.txt')
plogs=$(grep -l 'panicked at' "$W"/logs/*.log 2>/dev/null)
echo "SUMMARY $pass/$total"
[ -n "$bad" ] && echo "$bad" | sed 's/^/FAIL /'
[ -n "$cores" ] && echo "$cores" | sed 's/^/CORE /'
for p in $pfiles; do echo "PANICFILE $p: $(head -2 "$p" | tr '\n' ' ')"; done
[ -n "$plogs" ] && echo "$plogs" | sed 's/^/PANICLOG /'
cd / || exit 2
if [ -z "$bad$cores$pfiles$plogs" ] && [ "$total" -gt 0 ]; then
	rm -rf "$W" "$T"
	exit 0
fi
echo "LOGS $W/logs"
rm -rf "$T"
exit 1
