#!/bin/sh
# Tests the log and import checks of scripts/image-check-web.sh without Docker.
#
# - The "log" mode must reject either fixture password without exposing
#   it in the command arguments or the diagnostic.
# - The "imports" mode with symbol-name fixtures in the format of
#   `nm -D --undefined-only`: each fixture is the name of a glibc function,
#   not code. A faulty name fails the check, and a permitted name passes.
# - The "ignore-file" mode on docs/security/osv-scanner-web-debian.toml:
#   each entry that rests on W5 has a row with at least one symbol pattern
#   in the table faulty_imports. Then the CI job image-check checks the
#   imports of each such entry. Sample ignore files show that a missing
#   row fails, and a sample table shows that a row without a pattern fails.
#   Mixed sample files show the same result for indented entries and for
#   another order of the keys, and that the failure names the right ID.
#   Each line of another TOML syntax fails the check.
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

# Inspect grep's arguments on clean and rejected logs without recording them.
mkdir "$work/bin"
cat > "$work/bin/grep" <<'EOF'
#!/bin/sh
case "$*" in
  *"$WEB_TEST_DB_PASSWORD"*|*image-check-web-password*) : > "$ARG_LEAK" ;;
esac
exec "$REAL_GREP" "$@"
EOF
chmod +x "$work/bin/grep"
marker=fixture-auth-marker
real_grep=$(command -v grep)
check_log() {
  REAL_GREP="$real_grep" ARG_LEAK="$work/arg-leak" WEB_TEST_DB_PASSWORD=$marker \
    PATH="$work/bin:$PATH" sh "$script" log "$work/log" > "$work/out" 2>&1
}
echo '{"message":"listening"}' > "$work/log"
check_log || fail "a clean log was rejected"
for value in "$marker" image-check-web-password; do
  printf '{"message":"prefix-%s-suffix"}\n' "$value" > "$work/log"
  if check_log; then
    fail "a log holding a fixture password passed"
  elif ! grep -q 'the log holds a dummy secret' "$work/out"; then
    fail "a log holding a fixture password failed for another reason"
  fi
  case "$(cat "$work/out")" in
    *"$value"*) fail "the failure printed the fixture password" ;;
  esac
done
[ ! -e "$work/arg-leak" ] || fail "a fixture password reached grep's arguments"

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
  newlocale uselocale __res_state _res res_nquery __res_ninit; do
  rejects "$symbol"
done
# One name of each other pattern family (W5), and the environment (W4).
for symbol in re_search_2 rpmatch glob64 __glob64_time64 wordexp \
  iconv_open dcngettext bindtextdomain vfwscanf setenv clearenv; do
  rejects "$symbol"
done
# Permitted control: imports of the kind that the server has.
accepts memcpy malloc getaddrinfo strerror_r pthread_create __cxa_finalize \
  getenv catclose wcslen __res_init

# Cover the configuration part of the resolver decision independently of
# the symbol table. The images run this same script with no file argument.
(
  unset RES_OPTIONS
  guard="$root/scripts/image-check-resolver.sh"
  printf 'options ndots:1\n' > "$work/resolver"
  sh "$guard" "$work/resolver" || exit 1
  if RES_OPTIONS=no-aaaa sh "$guard" "$work/resolver" 2>/dev/null; then exit 1; fi
  if sh "$guard" "$work/missing" 2>/dev/null; then exit 1; fi
  printf 'options ndots:1 no-aaaa\n' > "$work/resolver"
  if sh "$guard" "$work/resolver" 2>/dev/null; then exit 1; fi
) || fail "the resolver guard must reject overrides and unreadable settings"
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

# Mixed files: a covered entry DEBIAN-CVE-2099-3 first, then an entry
# DEBIAN-CVE-2099-1 that rests on W5, in three equivalent TOML layouts of
# the same entries. $1 is the group comment of the entries, $2 the reason
# of DEBIAN-CVE-2099-1. Each file has the same two entries.
mixed_files() {
  covered='Web image, group glibc: accepted, not affected (W5).'
  printf '# --- %s ---\n[[IgnoredVulns]]\nid = "DEBIAN-CVE-2099-3"\neffectiveUntil = 2099-01-01\nreason = "%s"\n\n[[IgnoredVulns]]\nid = "DEBIAN-CVE-2099-1"\neffectiveUntil = 2099-01-01\nreason = "%s"\n' \
    "$1" "$covered" "$2" > "$work/original.toml"
  printf '  #--- %s\n[[IgnoredVulns]]\n  id = "DEBIAN-CVE-2099-3"\n  effectiveUntil = 2099-01-01\n  reason = "%s"\n\n  [[IgnoredVulns]]\nid = "DEBIAN-CVE-2099-1"\n\teffectiveUntil = 2099-01-01\n    reason = "%s"\n' \
    "$1" "$covered" "$2" > "$work/indented.toml"
  printf '# --- %s ---\n[[IgnoredVulns]]\nreason = "%s"\neffectiveUntil = 2099-01-01\nid = "DEBIAN-CVE-2099-3"\n\n[[IgnoredVulns]]\nreason = "%s"\nid="DEBIAN-CVE-2099-1" # the entry under test\neffectiveUntil = 2099-01-01\n' \
    "$1" "$covered" "$2" > "$work/reordered.toml"
}

# check_mixed NAME: the missing row and the row with the ID alone of
# DEBIAN-CVE-2099-1 fail in each layout and name that ID, not the ID of the
# covered entry. The complete table passes in each layout (control).
check_mixed() {
  for layout in original indented reordered; do
    for table in missing id-only complete; do
      case "$table" in
        missing) printf 'DEBIAN-CVE-2099-3 catopen\nW5 glob\n' ;;
        id-only) printf 'DEBIAN-CVE-2099-3 catopen\nDEBIAN-CVE-2099-1\nW5 glob\n' ;;
        complete) printf 'DEBIAN-CVE-2099-3 catopen\nDEBIAN-CVE-2099-1 catgets\nW5 glob\n' ;;
      esac > "$work/table"
      if sh "$script" ignore-file "$work/$layout.toml" "$work/table" > "$work/out" 2>&1; then
        [ "$table" = complete ] || fail "$1, $layout layout, $table row passes"
      elif [ "$table" = complete ]; then
        fail "$1, $layout layout, complete rows fail: $(cat "$work/out")"
      elif ! grep -q '^DEBIAN-CVE-2099-1 rests on W5' "$work/out" ||
        grep -q 'DEBIAN-CVE-2099-3' "$work/out"; then
        fail "$1, $layout layout, $table row fails without the right ID: $(cat "$work/out")"
      fi
    done
  done
}
# An accepted glibc entry (the group comment selects it) and an entry of
# another group with W5 in its reason.
mixed_files glibc 'Web image, group glibc: accepted, not affected. The server does not import it.'
check_mixed 'an accepted glibc entry'
mixed_files zlib 'Web image: accepted, not affected (W5).'
check_mixed 'an entry of another group with W5'

# rejected_line NAME LINE...: an ignore file with an entry that holds these
# lines fails with a parse error, also with a table row for each ID.
rejected_line() {
  name=$1
  shift
  { printf '# --- glibc ---\n[[IgnoredVulns]]\n'; printf '%s\n' "$@"; } > "$work/ignore.toml"
  printf 'DEBIAN-CVE-2099-1 catopen\nDEBIAN-CVE-2099-2 catgets\n' > "$work/table"
  if sh "$script" ignore-file "$work/ignore.toml" "$work/table" > "$work/out" 2>&1; then
    fail "$name passes"
  elif ! grep -q 'ignore.toml:[0-9]*: ' "$work/out"; then
    fail "$name fails without a parse error: $(cat "$work/out")"
  fi
}
reason='reason = "Web image, group glibc: accepted."'
date='effectiveUntil = 2099-01-01'
rejected_line 'an entry without a reason' 'id = "DEBIAN-CVE-2099-1"' "$date"
rejected_line 'an entry without an id' "$reason" "$date"
rejected_line 'an entry with two ids' 'id = "DEBIAN-CVE-2099-1"' 'id = "DEBIAN-CVE-2099-2"' "$reason"
rejected_line 'a quoted key' '"id" = "DEBIAN-CVE-2099-1"' "$reason"
rejected_line 'a dotted key' 'id = "DEBIAN-CVE-2099-1"' 'reason.text = "W5"' "$reason"
rejected_line 'a literal string' "id = 'DEBIAN-CVE-2099-1'" "$reason"
rejected_line 'a multi-line string' 'id = "DEBIAN-CVE-2099-1"' 'reason = """' 'W5' '"""'
rejected_line 'an escape in a string' 'id = "DEBIAN-CVE-2099-1"' 'reason = "Web image, group \"glibc\"."'
rejected_line 'an unknown key' 'id = "DEBIAN-CVE-2099-1"' "$reason" 'ignoreUntil = 2099-01-01'
rejected_line 'another table' 'id = "DEBIAN-CVE-2099-1"' "$reason" '[IgnoredVulns.extra]'
rejected_line 'an inline array of entries' 'id = "DEBIAN-CVE-2099-1"' "$reason" \
  'IgnoredVulns = [{ id = "DEBIAN-CVE-2099-2", reason = "W5" }]'
printf 'id = "DEBIAN-CVE-2099-1"\n%s\n' "$reason" > "$work/ignore.toml"
sh "$script" ignore-file "$work/ignore.toml" > /dev/null 2>&1 && fail "a key before the first header passes"

if [ "$failures" -gt 0 ]; then
  echo "image-check-web-test: $failures failures" >&2
  exit 1
fi
echo "image-check-web-test: pass"
