#!/usr/bin/env bash
# Prints CHANGELOG.md's section for $1 (a version like 0.3.12, or "Unreleased"), without its
# heading. A release must have notes, so a version with no section (or an empty one) fails;
# an empty Unreleased prints nothing.
#   --body: also append the install instructions GitHub release pages carry (the app drops them).
set -euo pipefail
body=false
[ "${1:-}" = --body ] && { body=true; shift; }
want=${1:?usage: release-notes.sh [--body] <version|Unreleased>}
want=${want#v}

notes=$(awk -v want="$want" '
  /^## / {
    h = substr($0, 4); sub(/ (—|-) .*/, "", h); sub(/^v/, "", h)
    on = (tolower(h) == tolower(want)); next
  }
  on { print }
' CHANGELOG.md | sed -e '/./,$!d' | sed -e ':a' -e '/^\n*$/{$d;N;ba' -e '}')

if [ -z "$notes" ] && [ "$(echo "$want" | tr A-Z a-z)" != unreleased ]; then
  echo "CHANGELOG.md has no notes for $want: add a '## $want — $(date +%F)' section" >&2
  exit 1
fi

printf '%s\n' "$notes"
if $body; then
  [ -n "$notes" ] && printf '\n---\n\n'
  cat <<'EOF'
Unsigned builds. macOS: after the first blocked launch, System Settings → Privacy & Security → Open Anyway (or run `xattr -dr com.apple.quarantine /Applications/openComposer.app`). Windows: SmartScreen → More info → Run anyway. Linux (x86_64 and ARM64): install the .deb or .rpm, or `chmod +x` the .AppImage and run it; stored certificates need a Secret Service keyring (GNOME Keyring or KWallet).
EOF
fi
