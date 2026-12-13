#!/bin/sh
set -eu
fail() { echo "$*" >&2; exit 1; }
for arg do
  case "$arg" in --pure|--dir|--variant) fail "Unrecognized flag: $arg in command opencode run" ;; esac
done
[ "$1" = --standalone ] || fail 'expected a private server: opencode --standalone'
shift
[ "$1" = run ] || fail 'expected opencode run'
shift
auto= format= model= agent=
while [ "$#" -gt 0 ]; do
  case "$1" in
    --auto) auto=1; shift ;;
    --format) format="$2"; shift 2 ;;
    -m|--model) model="$2"; shift 2 ;;
    --agent) agent="$2"; shift 2 ;;
    *) fail "Unrecognized flag: $1 in command opencode run" ;;
  esac
done
[ -n "$auto" ] || fail 'worker tools need --auto'
[ "$format" = json ] || fail 'expected JSON output'
[ "$model" = "$ATM_OC2_MODEL" ] || fail "wrong model/variant: $model"
[ "$agent" = local ] || fail "wrong agent: $agent"
case "$PWD" in "$ATM_OC2_ROOT"/.atm/clones/*) ;; *) fail "wrong working directory: $PWD" ;; esac
[ "$(git rev-parse --show-toplevel)" = "$PWD" ] || fail 'not in clone root'
[ ! -t 0 ] || fail 'worker must run without interactive input'
brief=$(cat)
[ -n "$brief" ] || fail 'missing worker brief'
skill=
case "$brief" in *ponytail-review*) skill=ponytail-review ;; esac
if [ -n "$skill" ]; then
  [ -f ".opencode/skills/$skill/SKILL.md" ] || fail "missing $skill skill"
else
  [ ! -e .opencode/skills/ponytail ] || fail 'the worker must not get the ponytail skill'
fi
printf '%s\n' "$PWD" >> "$ATM_OC2_CALLS"
echo '{"type":"step_start","timestamp":1,"sessionID":"ses_oc2","part":{"type":"step-start"}}'
echo '{"type":"reasoning","timestamp":2,"sessionID":"ses_oc2","part":{"type":"reasoning","text":"Checking the clone."}}'
if [ -z "$skill" ]; then
  echo fixed > a.txt
  echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh
  echo '{"type":"tool_use","timestamp":3,"sessionID":"ses_oc2","part":{"type":"tool",'\
'"callID":"call_oc2","tool":"bash","state":{"status":"completed",'\
'"input":{"command":"sh a_test.sh"},"output":"","title":"Test fix"}}}'
  sh a_test.sh
  report='{"test_file":"a_test.sh","changed_files":["a.txt","a_test.sh"],'
  report="$report"'"summary":"OpenCode 2 worker finished.","commands_run":["sh a_test.sh"]}'
else
  report='{"findings":[],"summary":"Lean already."}'
fi
text=$(printf '%s' "$report" | sed 's/"/\\"/g; s/^/"/; s/$/"/')
printf '{"type":"text","timestamp":4,"sessionID":"ses_oc2","part":{"type":"text","text":%s}}\n' "$text"
echo '{"type":"step_finish","timestamp":5,"sessionID":"ses_oc2","part":{"type":"step-finish",'\
'"reason":"stop","cost":0,"tokens":{"input":10,"output":20}}}'
