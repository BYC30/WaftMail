#!/usr/bin/env bash
set -euo pipefail

if (( $# != 1 )) || [[ ! -f "$1" ]]; then
  echo "::error::Expected exactly one macOS DMG."
  exit 1
fi

dmg="$1"
codesign --verify --strict "$dmg"
hdiutil verify "$dmg"

submission="$(xcrun notarytool submit "$dmg" \
  --apple-id "${APPLE_ID:?Missing Apple ID}" \
  --password "${APPLE_PASSWORD:?Missing Apple app-specific password}" \
  --team-id "${APPLE_TEAM_ID:?Missing Apple team ID}" \
  --wait --timeout 30m --output-format json)"
if ! jq -e '.status == "Accepted"' <<< "$submission" >/dev/null; then
  jq '{id, status, message}' <<< "$submission"
  echo "::error::Apple did not accept the disk image for notarization."
  exit 1
fi

xcrun stapler staple "$dmg"
xcrun stapler validate "$dmg"
codesign --verify --strict "$dmg"
spctl --assess --type open --context context:primary-signature "$dmg"
