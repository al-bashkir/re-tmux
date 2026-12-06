#!/bin/sh
# usage: sh tools/regress-limit-test.sh
# Check tools/regress-limit.sh with small scripts: the exit status passes
# through, and a script that does not end in time gives a snapshot, the TIMEOUT
# line and exit status 124, and leaves no process of its tree. Prints "ok" or
# the failed checks; the exit status is 0 only if all pass.
LIMIT=$(cd "$(dirname "$0")" && pwd)/regress-limit.sh
T=$(mktemp -d) || exit 2
trap 'rm -rf "$T"' 0
cd "$T" || exit 2
bad=0
check() { [ "$2" = "$3" ] || { echo "FAIL $1: got '$2', want '$3'"; bad=1; }; }

printf 'exit 3\n' > fails.sh
sh "$LIMIT" 5 fails.sh > out 2>&1
check "status of a script that fails" $? 3
check "output of a script that fails" "$(cat out)" ""

printf 'sleep 0.5; echo hello\n' > passes.sh
sh "$LIMIT" 997 passes.sh > out 2>&1
check "status of a script that passes" $? 0
check "output of a script that passes" "$(cat out)" hello
check "watchdog sleep left" "$(ps -eo args | grep -c '^sleep 997$')" 0

# A child in the background and one in the foreground, as a script with a
# command-prompt client and a send-keys client.
printf 'sleep 1001 &\nsleep 1002\n' > hangs.sh
t0=$(date +%s)
sh "$LIMIT" 2 hangs.sh > out 2>&1
check "status of a script that hangs" $? 124
check "time of a script that hangs" "$(( $(date +%s) - t0 <= 5 ))" 1
check "TIMEOUT line" "$(grep -c '^hangs.sh: TIMEOUT after 2 s$' out)" 1
check "snapshot shows the child" "$(grep -q 'sleep 1002' out && echo yes)" yes
check "children left" "$(ps -eo args | grep -c '^sleep 100[12]$')" 0

[ $bad = 0 ] && echo ok
exit $bad
