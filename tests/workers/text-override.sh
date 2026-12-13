#!/bin/sh
set -eu
n=1
while [ -f "$ATM_TEXT_CAPTURE/$n.args" ]; do n=$((n+1)); done
printf '%s\000' "$@" > "$ATM_TEXT_CAPTURE/$n.args"
cat > "$ATM_TEXT_CAPTURE/$n.stdin"
for skill in ponytail ponytail-review; do
  path=".claude/skills/$skill/SKILL.md"
  if [ -f "$path" ]; then cp "$path" "$ATM_TEXT_CAPTURE/$n.$skill"; fi
done
if [ "$n" -eq 1 ]; then
  echo fixed > a.txt
  echo 'grep -q fixed a.txt && ! grep -q broken a.txt' > a_test.sh
  if [ "${ATM_TEXT_FIX:-}" = yes ]; then
    echo 'grep -q repaired a.txt || { echo repair-needed; exit 1; }' >> a_test.sh
  fi
elif [ "$n" -eq 2 ] && [ "${ATM_TEXT_FIX:-}" = yes ]; then
  echo repaired >> a.txt
fi
if [ "$ATM_TEXT_REJECT" = yes ] && [ "$n" -eq 1 ]; then
  printf '%s\n' '{"type":"system","session_id":"text-session"}'
  printf '%s\n' '{"type":"result","result":"not json"}'
elif [ "$n" -le "$ATM_TEXT_WORKER_CALLS" ]; then
  printf '%s\n' '{"type":"result","result":"{\"test_file\":\"a_test.sh\",'\
'\"changed_files\":[\"a.txt\",\"a_test.sh\"],\"summary\":\"fixed\",\"commands_run\":[]}"}'
else
  printf '%s\n' '{"type":"result","result":"{\"findings\":[],\"summary\":\"lean\"}"}'
fi
