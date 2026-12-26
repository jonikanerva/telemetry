#!/bin/sh
# CVE-2026-148716 requires RES_NOAAAA. Check both images as the service
# user. Never print resolver contents. The host can replace resolv.conf.
# No release step repeats this on Railway (owner decision, issue #147).
set -eu

if [ "${RES_OPTIONS+x}" = x ]; then
  echo "unexpected RES_OPTIONS" >&2
  exit 1
fi

# Test fixtures pass a file. The container uses its own resolver config.
config="$(cat "${1:-/etc/resolv.conf}")" || exit 1
case "$config" in
  *no-aaaa*) echo "unexpected no-aaaa in resolver config" >&2; exit 1 ;;
esac
