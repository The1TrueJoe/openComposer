#!/usr/bin/env bash
# The version a CI build carries: a tag's own (v1.2.3 -> 1.2.3), otherwise tauri.conf.json's
# plus the run number as build metadata, so dev builds order by build (app/src/updates.rs).
set -euo pipefail
if [ "${GITHUB_REF_TYPE:-}" = tag ]; then
  echo "${GITHUB_REF_NAME#v}"
else
  echo "$(node -p 'require("./app/tauri.conf.json").version')+${GITHUB_RUN_NUMBER}"
fi
