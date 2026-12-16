#!/bin/sh
# The owner runs this in a private terminal. Only the service executable
# writes the one-time code to stdout. Never capture it in CI or a log.
set -eu

project=769d9bca-f98e-49a6-a504-d13129362170
if [ -z "${TELEMETRY_SSH_IDENTITY:-}" ]; then
  exec railway ssh --project "$project" --service telemetry-web --environment production \
    -- /usr/local/bin/telemetry-web-server reset-passkey
fi

# An explicit local identity avoids trying unrelated SSH agent keys.
# Resolve the instance each time. Do not write to the user's SSH config.
config=$(railway ssh config --project "$project" --service telemetry-web --environment production --dry-run)
target=$(printf '%s\n' "$config" | awk '$1 == "User" {print $2}')
case "$target" in
  ''|*[!0-9a-f-]*) echo "Cannot identify the running web instance." >&2; exit 1 ;;
esac
[ "${#target}" -eq 36 ] || exit 1
exec ssh -T -o IdentitiesOnly=yes -o IdentityAgent=none -i "$TELEMETRY_SSH_IDENTITY" \
  "$target@ssh.railway.com" /usr/local/bin/telemetry-web-server reset-passkey
