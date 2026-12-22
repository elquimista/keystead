#!/bin/sh
# Signs Sparkle's helpers inside the app as the app itself is signed, with the Hardened
# Runtime: they come ad hoc signed, the app's sandbox runs them only once they're signed as
# it is, and the app must stay notarizable. Leaves out Sparkle's Downloader service, which
# the app doesn't use: it has network access of its own. Xcode runs this after embedding
# Sparkle, with the identity it signs the app with; the release workflow runs it again with
# the team's certificate before signing the app.
#
#   scripts/sign-sparkle.sh <Keystead.app> <identity, or - for ad hoc> [codesign options...]
set -eu
app=$1
identity=$2
shift 2
sparkle="$app/Contents/Frameworks/Sparkle.framework"
helpers="$sparkle/Versions/B"
if [ ! -d "$sparkle" ]; then
    echo "error: $sparkle isn't there; Sparkle should be embedded before this runs" >&2
    exit 1
fi
rm -rf "$helpers/XPCServices/Downloader.xpc"
for code in "$helpers/XPCServices/Installer.xpc" "$helpers/Autoupdate" "$helpers/Updater.app" "$sparkle"; do
    /usr/bin/codesign --force --sign "$identity" --options runtime "$@" "$code"
done
