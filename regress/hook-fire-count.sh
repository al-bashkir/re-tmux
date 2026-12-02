#!/bin/sh

# A hook counts how many times it fired and when it fired last (tmux 27ab96b284
# "Store count of how many times a hook is fired and the last time"): show-hooks
# has the formats hook_fire_count and hook_fire_time. A hook that did not fire
# has a count of 0 and no time. A subscription (set-hook -B) counts each change
# of its value.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# count HOOK: the fire count of a hook and the time as a number of seconds.
count() { $TMUX show-hooks -gF '#{hook_fire_count}:#{?hook_fire_time,#{hook_fire_time},none}' "$1"; }
wait_count() {
	i=0
	while [ $i -lt 40 ]; do
		[ "$(count "$1" | cut -d: -f1)" = "$2" ] && return 0
		i=$((i + 1))
		sleep 0.2
	done
	fail "$1: fire count '$(count "$1")', expected $2"
}

$TMUX new -d -x80 -y24 -s one -n w1 'sleep 100' || exit 1

# A hook that did not fire.
$TMUX set-hook -g window-renamed 'set -g @renamed yes' || fail "set-hook"
[ "$(count window-renamed)" = "0:none" ] || fail "before: $(count window-renamed)"

# Each time it fires the count goes up and there is a time.
before=$(date +%s)
$TMUX rename-window -t one:0 first || fail "rename-window first"
wait_count window-renamed 1
$TMUX rename-window -t one:0 second || fail "rename-window second"
wait_count window-renamed 2
after=$(date +%s)
secs=$(count window-renamed | cut -d: -f2)
case "$secs" in
none|*[!0-9]*) ;;
*) [ "$secs" -ge "$before" ] && [ "$secs" -le "$after" ] || fail "time $secs not in $before..$after" ;;
esac
[ "$secs" != none ] || fail "no fire time after the hook fired"

# A subscription counts the changes of its value (the first value is not one).
$TMUX set -g @v one || fail "set @v"
$TMUX set-hook -g -B '@watch::#{@v}' 'set -g @seen "#{hook_value}"' || fail "set-hook -B"
mon() { $TMUX show-hooks -g -BF '#{hook_fire_count}:#{?hook_fire_time,time,none}' @watch; }
[ "$(mon)" = "0:none" ] || fail "subscription before: $(mon)"
# Wait for the first check, which takes the value that is there.
sleep 1.5
[ "$(mon)" = "0:none" ] || fail "subscription after the first check: $(mon)"
$TMUX set -g @v two || fail "set @v two"
i=0
while [ $i -lt 40 ]; do
	[ "$(mon)" = "1:time" ] && break
	i=$((i + 1))
	sleep 0.2
done
[ "$(mon)" = "1:time" ] || fail "subscription after: $(mon)"

$TMUX kill-server 2>/dev/null
exit 0
