#!/bin/bash
# Signs a release's Mac zip for Sparkle and writes the feed the app's updates read,
# build/publish/updates-macos.xml, then signs the feed too (Info.plist requires both): for
# the macOS workflow, after it zips the app. The key's private half comes in
# UPDATE_SIGNING_KEY, as Sparkle's generate_keys -x exports it; the workflow checks first that
# it's the one the app trusts (KEYSTEAD_UPDATE_KEY). What changed is the version's section of
# CHANGELOG.md, as GitHub renders it.
#
#   GITHUB_REF_NAME=v0.52.0 GITHUB_REPOSITORY=elquimista/keystead UPDATE_SIGNING_KEY=… \
#       scripts/write-update-feed.sh [path to Sparkle's sign_update]
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${GITHUB_REF_NAME#v}"
REPOSITORY="${GITHUB_REPOSITORY:-elquimista/keystead}"
APP=build/DerivedData/Build/Products/Release/Keystead.app
ZIP="build/publish/Keystead-$VERSION-macos.zip"
FEED=build/publish/updates-macos.xml
if [ -z "${UPDATE_SIGNING_KEY:-}" ]; then
    echo "::error::Set the UPDATE_SIGNING_KEY secret of the release environment to sign updates; see Releasing in README.md."
    exit 1
fi

# Sparkle's sign_update, from its release, checked against the SHA-256 pinned here, unless
# one is given.
SIGN=${1:-}
if [ -z "$SIGN" ]; then
    SPARKLE_VERSION=2.11.0
    SPARKLE_SHA256=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
    TOOLS=$(mktemp -d)
    curl -fsSL -o "$TOOLS/sparkle.tar.xz" \
        "https://github.com/sparkle-project/Sparkle/releases/download/$SPARKLE_VERSION/Sparkle-$SPARKLE_VERSION.tar.xz"
    echo "$SPARKLE_SHA256  $TOOLS/sparkle.tar.xz" | shasum -a 256 -c - > /dev/null
    tar -xJf "$TOOLS/sparkle.tar.xz" -C "$TOOLS" ./bin/sign_update
    SIGN="$TOOLS/bin/sign_update"
fi

plist() { /usr/libexec/PlistBuddy -c "Print $1" "$APP/Contents/Info.plist"; }
BUILD=$(plist CFBundleVersion)
SHORT=$(plist CFBundleShortVersionString)
MINIMUM=$(plist LSMinimumSystemVersion)
BUNDLE=$(plist CFBundleIdentifier)

SIGNATURE=$(printf '%s' "$UPDATE_SIGNING_KEY" | "$SIGN" --ed-key-file - -p "$ZIP")
LENGTH=$(stat -f %z "$ZIP")

# What changed: the lines under "## <version>" in CHANGELOG.md, up to the next version's,
# as the release page has them, rendered as GitHub renders them.
NOTES=$(awk -v heading="## $VERSION" '
    $0 == heading { found = 1; next }
    found && /^## / { exit }
    found { print }
' ../../CHANGELOG.md)
if [ -n "$NOTES" ]; then
    AUTHORIZATION=()
    if [ -n "${GH_TOKEN:-}" ]; then AUTHORIZATION=(-H "Authorization: Bearer $GH_TOKEN"); fi
    HTML=$(python3 -I -c 'import json, sys; print(json.dumps({"text": sys.stdin.read(), "mode": "gfm"}))' <<< "$NOTES" \
        | curl -fsSL -X POST ${AUTHORIZATION[@]+"${AUTHORIZATION[@]}"} -H "Accept: application/vnd.github+json" \
            --data-binary @- https://api.github.com/markdown)
else
    HTML="<p>Keystead $SHORT.</p>"
fi
if [[ "$HTML" == *"]]>"* ]]; then
    echo "::error::What changed in $VERSION can't go in the feed as it is: it has ]]>."
    exit 1
fi

cat > "$FEED" <<FEED
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
    <channel>
        <title>Keystead</title>
        <link>https://github.com/$REPOSITORY/releases</link>
        <sparkle:bundleIdentifier>$BUNDLE</sparkle:bundleIdentifier>
        <item>
            <title>Keystead $SHORT</title>
            <pubDate>$(LC_ALL=C date -u "+%a, %d %b %Y %H:%M:%S +0000")</pubDate>
            <sparkle:version>$BUILD</sparkle:version>
            <sparkle:shortVersionString>$SHORT</sparkle:shortVersionString>
            <sparkle:minimumSystemVersion>$MINIMUM</sparkle:minimumSystemVersion>
            <sparkle:fullReleaseNotesLink>https://github.com/$REPOSITORY/releases/tag/v$VERSION</sparkle:fullReleaseNotesLink>
            <description><![CDATA[$HTML]]></description>
            <enclosure url="https://github.com/$REPOSITORY/releases/download/v$VERSION/Keystead-$VERSION-macos.zip" length="$LENGTH" type="application/octet-stream" sparkle:edSignature="$SIGNATURE"/>
        </item>
    </channel>
</rss>
FEED
printf '%s' "$UPDATE_SIGNING_KEY" | "$SIGN" --ed-key-file - "$FEED" > /dev/null
echo "Signed $ZIP and wrote $FEED for Keystead $SHORT (build $BUILD)"
