#!/bin/sh
# Tests the import check of scripts/image-check-web.sh (W4 and W5 of
# docs/security/image-advisories.md, "Web image") without Docker:
#
# - The "imports" mode with symbol-name fixtures in the format of
#   `nm -D --undefined-only`: each fixture is the name of a glibc function,
#   not code. A faulty name fails the check, and a permitted name passes.
# - The "ignore-file" mode on docs/security/osv-scanner-web-debian.toml:
#   each entry that rests on W5 has a row with at least one symbol pattern
#   in the table faulty_imports. Then the CI job image-check checks the
#   imports of each such entry. Sample ignore files show that a missing
#   row fails, and a sample table shows that a row without a pattern fails.
#
# `mise run checks` and `mise run light` run this script.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd -P)
script="$root/scripts/image-check-web.sh"
ignore_file="$root/docs/security/osv-scanner-web-debian.toml"
work=$(mktemp -d "${TMPDIR:-/tmp}/image-check-web-test.XXXXXX")
trap 'rm -rf "$work"' EXIT
failures=0

fail() {
  echo "image-check-web-test: FAIL: $*" >&2
  failures=$((failures + 1))
}

# rejects SYMBOL: the import check fails on a list with SYMBOL among
# permitted imports, and names SYMBOL.
rejects() {
  printf '                 U memcpy@GLIBC_2.14\n                 U %s@GLIBC_2.2.5\n                 w __gmon_start__\n' "$1" > "$work/nm"
  if sh "$script" imports < "$work/nm" > "$work/out" 2>&1; then
    fail "the import $1 passes"
  elif ! grep -q "^imports $1 (" "$work/out"; then
    fail "the import $1 fails without its name: $(cat "$work/out")"
  fi
}

# accepts SYMBOL...: the import check passes on a list of these symbols.
accepts() {
  : > "$work/nm"
  for symbol in "$@"; do
    printf '                 U %s@GLIBC_2.2.5\n' "$symbol" >> "$work/nm"
  done
  sh "$script" imports < "$work/nm" > "$work/out" 2>&1 ||
    fail "permitted imports fail: $(cat "$work/out")"
}

# The entry points of each accepted glibc advisory of the web ignore file.
for symbol in regcomp regexec catopen catgets wcrtomb __wcrtomb_chk \
  wcsrtombs __wcsrtombs_chk wcsnrtombs __wcsnrtombs_chk setlocale \
  newlocale uselocale; do
  rejects "$symbol"
done
# One name of each other pattern family (W5), and the environment (W4).
for symbol in re_search_2 rpmatch glob64 __glob64_time64 wordexp \
  iconv_open dcngettext bindtextdomain vfwscanf setenv clearenv; do
  rejects "$symbol"
done
# Permitted control: imports of the kind that the server has.
accepts memcpy malloc getaddrinfo strerror_r pthread_create __cxa_finalize \
  getenv catclose wcslen
# A symbol without a version and a weak symbol.
printf '                 U catopen\n' > "$work/nm"
sh "$script" imports < "$work/nm" > /dev/null 2>&1 && fail "catopen without a version passes"
printf '                 w __gmon_start__\n' > "$work/nm"
sh "$script" imports < "$work/nm" > /dev/null 2>&1 || fail "a weak permitted symbol fails"
# No import at all: nm read the wrong file.
sh "$script" imports < /dev/null > /dev/null 2>&1 && fail "an empty import list passes"

# The web ignore file: each entry that rests on W5 has a row.
sh "$script" ignore-file "$ignore_file" > "$work/out" 2>&1 ||
  fail "the web ignore file: $(cat "$work/out")"

# ignore_file_fails NAME GROUP REASON [TABLE_FILE]: an ignore file with one
# entry of an advisory without a row (or with a row without a pattern in
# TABLE_FILE) fails.
ignore_file_fails() {
  printf '# --- %s ---\n[[IgnoredVulns]]\nid = "DEBIAN-CVE-2099-1"\neffectiveUntil = 2099-01-01\nreason = "%s"\n' "$2" "$3" > "$work/ignore.toml"
  if sh "$script" ignore-file "$work/ignore.toml" ${4:+"$4"} > "$work/out" 2>&1; then
    fail "$1 passes"
  elif ! grep -q DEBIAN-CVE-2099-1 "$work/out"; then
    fail "$1 fails without the ID: $(cat "$work/out")"
  fi
}
ignore_file_fails 'an accepted glibc entry without a row' glibc \
  'Web image, group glibc: accepted, not affected. The server does not import it.'
ignore_file_fails 'an entry of another group with W5 and without a row' zlib \
  'Web image: accepted, not affected (W5).'
# A sample table: the row of the entry has the ID but no symbol pattern.
printf 'DEBIAN-CVE-2099-1\nW5 glob\n' > "$work/table"
ignore_file_fails 'an accepted glibc entry with a row without a pattern' glibc \
  'Web image, group glibc: accepted, not affected. The server does not import it.' \
  "$work/table"
# Permitted control: the same entry and table with one pattern in the row.
printf 'DEBIAN-CVE-2099-1 catopen\nW5 glob\n' > "$work/table"
sh "$script" ignore-file "$work/ignore.toml" "$work/table" > "$work/out" 2>&1 ||
  fail "an accepted glibc entry with a row with a pattern fails: $(cat "$work/out")"
# Permitted control: a glibc entry that the build fixes needs no row.
printf '# --- glibc ---\n[[IgnoredVulns]]\nid = "DEBIAN-CVE-2099-2"\neffectiveUntil = 2099-01-01\nreason = "Web image, group fixed in the build."\n' > "$work/ignore.toml"
sh "$script" ignore-file "$work/ignore.toml" > "$work/out" 2>&1 ||
  fail "a glibc entry that the build fixes fails: $(cat "$work/out")"
# A file without an entry: the path is wrong.
: > "$work/ignore.toml"
sh "$script" ignore-file "$work/ignore.toml" > /dev/null 2>&1 && fail "an ignore file without an entry passes"

if [ "$failures" -gt 0 ]; then
  echo "image-check-web-test: $failures failures" >&2
  exit 1
fi
echo "image-check-web-test: pass"
