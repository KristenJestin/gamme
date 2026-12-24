#!/usr/bin/env bash
# Runs a test of the play screen many times, with a fault or none, and says how often it passed and
# what its failures said. Never merged.
set -u
bin=$1
wrong=0

# <test> <fault, or none> <times> <passes expected, or any> [what a failure must say]
try() {
  local test="play_screen::tests::$1" fault=$2 times=$3 expected=$4 says=${5:-} passed=0 told=0 out
  for _ in $(seq "$times"); do
    out=$(PROOF_FAULT="$fault" timeout 120 "$bin" --exact "$test" --nocapture 2>&1)
    if [ $? -eq 0 ] && grep -q '1 passed' <<< "$out"; then
      passed=$((passed + 1))
      [ "$1" != "$dense" ] || grep 'sessions: a key' <<< "$out"
    elif [ -n "$says" ] && grep -q -- "$says" <<< "$out"; then
      told=$((told + 1))
    fi
  done
  echo "== $1, fault $fault: $passed of $times passed, $told failed saying '$says'"
  if [ "$passed" -lt "$times" ]; then
    grep -E -A4 'panicked at' <<< "$out" | head -n 12
  fi
  if [ "$expected" != any ] && { [ "$passed" -ne "$expected" ] || [ $((passed + told)) -ne "$times" ]; }; then
    echo "!! expected $expected"
    wrong=1
  fi
}

again=what_was_played_before_the_piece_is_opened_again_is_one_session
left=what_was_just_played_is_written_as_the_piece_is_left
dense=a_dense_piece_is_played_as_fast_while_it_is_recorded_on_a_disk_that_hangs

try old_opened_again none 20 any
try old_opened_again hold 20 0 'left: \[0\]'
try "$again" none 20 20
try "$again" hold 20 20
try "$again" lose 5 0 'the note is lost'
try "$again" leak 3 0 'the session goes on'

try old_left hold 10 10
try old_left lose 5 5
try "$left" none 20 20
try "$left" hold 10 10
try "$left" lose 5 0 'the note is lost'
try "$left" leak 3 0 'the session goes on'

for quit in what_was_just_played_is_written_as_the_app_quits \
  two_sessions_not_written_yet_are_as_the_app_quits \
  what_was_just_played_is_written_as_the_window_is_closed; do
  try "$quit" none 10 any
  try "$quit" hold 5 any
done

try "$dense" none 5 any
try "$dense" hold 5 any
exit "$wrong"
