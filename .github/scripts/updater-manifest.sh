#!/usr/bin/env bash
# Writes latest.json for the in-app updater from the signed assets already on release $1 and
# uploads it there. One job after all builds, so parallel builds can't overwrite each other's
# entries. Keys are the updater's `{os}-{arch}[-{installer}]` targets.
set -euo pipefail
tag=$1
version=$(bash .github/scripts/version.sh)
repo=$GITHUB_REPOSITORY
work=$(mktemp -d)

gh release download "$tag" -R "$repo" -p '*.sig' -D "$work"
platforms='{}'
add() { # target asset
  local sig="$work/$2.sig"
  [ -f "$sig" ] || { echo "no signature for $2; skipped"; return 0; }
  platforms=$(jq -c --arg k "$1" --arg u "https://github.com/$repo/releases/download/$tag/$2" --rawfile s "$sig" \
    '. + {($k): {url: $u, signature: ($s | gsub("\\s"; ""))}}' <<<"$platforms")
}
while read -r f; do
  case "$f" in
    *.sig) ;;
    *.app.tar.gz) add darwin-aarch64 "$f"; add darwin-x86_64 "$f" ;; # universal
    *-setup.exe) add windows-x86_64 "$f"; add windows-x86_64-nsis "$f" ;;
    *_amd64.AppImage) add linux-x86_64 "$f"; add linux-x86_64-appimage "$f" ;;
    *_aarch64.AppImage) add linux-aarch64 "$f"; add linux-aarch64-appimage "$f" ;;
    *_amd64.deb) add linux-x86_64-deb "$f" ;;
    *_arm64.deb) add linux-aarch64-deb "$f" ;;
    *.x86_64.rpm) add linux-x86_64-rpm "$f" ;;
    *.aarch64.rpm) add linux-aarch64-rpm "$f" ;;
  esac
done < <(gh release view "$tag" -R "$repo" --json assets --jq '.assets[].name')

[ "$platforms" != '{}' ] || { echo "no signed assets on $tag" >&2; exit 1; }
# The app shows these before updating: the release's own notes, without the install footer.
if [ "${GITHUB_REF_TYPE:-}" = tag ]; then
  notes=$(bash .github/scripts/release-notes.sh "$tag")
else
  notes=$(bash .github/scripts/release-notes.sh Unreleased)
  [ -n "$notes" ] || notes="A development build of main (${GITHUB_SHA:0:7})."
fi
jq -n --arg v "$version" --arg d "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --arg n "$notes" \
  --argjson p "$platforms" '{version: $v, notes: $n, pub_date: $d, platforms: $p}' > "$work/latest.json"
cat "$work/latest.json"
gh release upload "$tag" -R "$repo" --clobber "$work/latest.json"
