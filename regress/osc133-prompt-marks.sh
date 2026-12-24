#!/bin/sh

# Fails on tmux 3.8 on purpose: it marks k=s only for OSC 133 P and moves a mark that is set.

# The OSC 133 marks of a line: secondary prompts, and the first marker stays.

. ./input-common.inc

start_pane_history second 40 5 'a\033]133;A;k=s\007\r\nb\033]133;N;k=c;x\007\r\nc\033]133;P;k=c\007\r\n\033]133;A;k=x\007d'
check_raw_matches second 'L 0 .*flags=SECOND_PROMPT.*osc133=1,0,0,0,0'
check_raw_matches second 'L 1 .*flags=SECOND_PROMPT.*osc133=1,0,0,0,0'
check_raw_matches second 'L 2 .*flags=SECOND_PROMPT.*osc133=1,0,0,0,0'
check_raw_matches second 'L 3 .*flags=START_PROMPT.*osc133=0,0,0,0,0'

start_pane_history first 40 5 'ab\033]133;A\007cd\033]133;P;k=s\007\033]133;B\007ef\033]133;I\007\033]133;C\007gh\033]133;C\007'
check_raw_matches first \
    'L 0 .*flags=START_PROMPT,START_COMMAND,START_OUTPUT.*osc133=2,4,6,0,0'

# A command that ends without a status has no status mark.
start_pane_history status 40 5 'a\033]133;D\007\r\nb\033]133;D;0\007'
check_raw_matches status 'L 0 .*flags=END_OUTPUT\[.*osc133=0,0,0,1,0'
check_raw_matches status 'L 1 .*flags=END_OUTPUT,END_OUTPUT_STATUS\[.*osc133=0,0,0,1,0'

$TMUX kill-server 2>/dev/null
exit $exit_status
