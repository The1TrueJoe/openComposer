#!/usr/bin/env bash
# The UI never polls: what changes is pushed, and a pane follows the event (useFollow in
# ui/src/lib/ui.ts). Where a source has no push, the backend reads it once for every window and
# sends the result. A timer that isn't a poll, such as a clock on screen, is listed in
# ui/timers-allowed.txt with why. The fixture backend (ui/src/lib/mock*) is the backend.
set -euo pipefail
cd "$(dirname "$0")/../.."
allowed=$(grep -v '^#' ui/timers-allowed.txt | awk 'NF { print $1 }')
hits=$(grep -rnE 'setInterval|refetchInterval|setTimeout\(\s*(read|poll|load|reload|refresh)\b' ui/src \
  --include='*.ts' --include='*.tsx' | grep -v '^ui/src/lib/mock' || true)
bad=""
while IFS= read -r line; do
  [ -z "$line" ] && continue
  file=${line%%:*}
  grep -qxF "$file" <<< "$allowed" || bad+="$line"$'\n'
done <<< "$hits"
if [ -n "$bad" ]; then
  echo "::error::A timer in the UI looks like polling. Follow a pushed event instead (useFollow in ui/src/lib/ui.ts), or list a timer that isn't a poll in ui/timers-allowed.txt with why."
  printf '%s' "$bad"
  exit 1
fi
echo "No polling in the UI."
