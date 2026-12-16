#!/bin/sh
# Builds the web image (webapp/Dockerfile) and checks the running
# container (STACK.md section 3, task image-check). The CI job image-check
# runs it on linux/amd64 after scripts/image-check.sh. It needs Docker,
# curl, jq, gzip, and nm (binutils). It pushes no image and uses no secret.
#
# The container gets the variables of a Railway start: PORT, a commit SHA
# in RAILWAY_GIT_COMMIT_SHA, WEB_PUBLIC_ORIGIN, a DATABASE_URL with a dummy
# password, and an isolated TLS PostgreSQL login store. The vehicle
# database stays unreachable. The log must show neither test password.
# The checks:
#  1. The server is PID 1 and runs as user and group 10001 (real,
#     effective, saved, and file system), with no permitted and no
#     effective capabilities. The script prints the supplementary groups,
#     the bounding and ambient capabilities, and NoNewPrivs, but does not
#     check them: the image has no setpriv step, so Docker sets them.
#     The server binary links only glibc and libgcc_s, imports none of
#     the faulty glibc functions of the table faulty_imports below, and
#     imports no function that changes the environment (W3, W4, and W5 of
#     docs/security/image-advisories.md, "Web image").
#  2. /health answers 200 with the JSON status ok, the version of
#     RAILWAY_GIT_COMMIT_SHA, and Cache-Control no-store, without a
#     vehicle database.
#  3. Each security header of the server has its value on /, on /health,
#     on an unknown /api/ path, and on an asset.
#  4. An unknown /api/v1/ path answers 404 with application/problem+json,
#     the code not_found, and Cache-Control no-store.
#  5. A missing asset answers 404, not the index.html body.
#  6. / and a deep link answer 200 with text/html, Cache-Control no-store,
#     and the version meta with the commit SHA in place of the
#     placeholder. /robots.txt disallows every path.
#  7. An asset answers with Content-Encoding gzip and the immutable
#     Cache-Control when the client accepts gzip, and without
#     Content-Encoding when the client does not.
#  8. Each log line is a JSON value, and the log holds neither dummy
#     secret.
#  9. On SIGTERM (docker stop), the server ends with exit code 0 within
#     the 15 s of the Railway draining time.
# 10. A second container with an init as PID 1 (docker run --init), as on
#     Railway: the server is a child of the init, /health answers 200, and
#     SIGTERM through the init ends the server within 15 s with exit
#     code 0. The init of Docker (tini) is not the init of Railway
#     (podman-init).
# 11. The compressed size of the image (docker save | gzip) is at most the
#     budget of 100 MB (STACK.md section 4).
#
# The container publishes its port on 127.0.0.1:18081 of the host, so the
# port must be free.
#
# Three modes need no Docker. scripts/image-check-web-test.sh uses them:
#   scripts/image-check-web.sh log FILE
#     Checks a synthetic container log with WEB_TEST_DB_PASSWORD.
#   scripts/image-check-web.sh imports < NM_OUTPUT
#     Applies the import check of step 1 to the output of
#     `nm -D --undefined-only`.
#   scripts/image-check-web.sh ignore-file IGNORE_FILE [TABLE_FILE]
#     Fails when an entry of the ignore file rests on W5 and the table
#     faulty_imports has no row with its ID and at least one symbol
#     pattern, or when a line is not of the accepted syntax
#     (check_ignore_file). TABLE_FILE replaces the table only for the
#     test fixtures.
# set -f: the patterns of the table are not file names.
set -euf

# The glibc entry points that the server must not import (W4, W5). Each row
# for the resolver guards access to mutable state. Normal getaddrinfo
# remains necessary. The image and release checks cover resolver options.
# Each row has a key and its symbol patterns. The key is the ID of the advisory, or
# W5 for the earlier glibc advisories, or W4 for the functions that change
# the environment. An entry of docs/security/osv-scanner-web-debian.toml
# that rests on W5 needs a row with its ID and at least one symbol pattern
# ("ignore-file" mode): an accepted glibc entry, or an entry with W5 in its
# reason. The review of a row checks that its patterns are the right ones.
faulty_imports='
DEBIAN-CVE-2026-145112 regcomp regexec
DEBIAN-CVE-2026-146837 catopen catgets
DEBIAN-CVE-2026-146838 wcrtomb __wcrtomb_chk wcsrtombs __wcsrtombs_chk wcsnrtombs __wcsnrtombs_chk setlocale newlocale uselocale
DEBIAN-CVE-2026-148716 __res_state _res res_n* __res_n*
W5 re_comp re_exec re_compile_* re_search* re_match* re_set_registers rpmatch glob glob64 __glob64* wordexp iconv iconv_open iconv_close *gettext bindtextdomain bind_textdomain_codeset textdomain *wscanf
W4 setenv putenv unsetenv clearenv
'

# Prints the key of the first row with a pattern that matches $1, or
# nothing.
faulty_import_key() {
  printf '%s\n' "$faulty_imports" | while read -r key patterns; do
    for pattern in $patterns; do
      # shellcheck disable=SC2254 # $pattern is a glob of the table.
      case "$1" in $pattern) echo "$key" && exit 0 ;; esac
    done
  done
}

# Reads the output of `nm -D --undefined-only` and prints each faulty
# import with its key. Fails when it prints a line or when the input lists
# no import.
check_imports() {
  symbols="$(awk '{ print $2 }' | sed 's/@.*//')"
  if [ -z "$symbols" ]; then
    echo "nm lists no import" >&2
    return 1
  fi
  found=0
  for symbol in $symbols; do
    key="$(faulty_import_key "$symbol")"
    if [ -n "$key" ]; then
      echo "imports $symbol ($key)"
      found=1
    fi
  done
  return "$found"
}

# Prints the ID of each entry of the ignore file $1 that rests on W5 and
# has no row with at least one symbol pattern in the table: faulty_imports,
# or the file $2 when it is given. Fails when it prints an ID, when the
# file has no entry, when a line is not part of the accepted syntax, or
# when a file cannot be read.
#
# The awk program reads each [[IgnoredVulns]] entry as a whole, until the
# next header or the end of the file. Indentation and the order of the keys
# in an entry do not change the result. The group of an entry is the first
# word after "# ---" in the last such comment above its header. No pinned
# tool of the project parses TOML, so the program accepts only the syntax
# of the ignore file: blank lines, comments, the header [[IgnoredVulns]],
# the keys id and reason as basic strings on one line without an escape,
# and the key effectiveUntil as a date. It rejects each other line. Each
# entry needs one id and one reason. Thus no entry that osv-scanner reads
# can pass without the check of its own ID.
check_ignore_file() {
  [ -r "$1" ] || { echo "cannot read $1" >&2; return 1; }
  table="$faulty_imports"
  if [ -n "${2:-}" ]; then
    [ -r "$2" ] || { echo "cannot read $2" >&2; return 1; }
    table="$(cat "$2")"
  fi
  if ! ids="$(awk '
    function reject(message) {
      print FILENAME ":" FNR ": " message
      failed = 1
      exit 1
    }
    # Prints the ID of the open entry when the entry rests on W5.
    function close_entry() {
      if (!open) return
      if (id == "") reject("the entry of line " start " has no id")
      if (reason == "") reject("the entry " id " has no reason")
      if ((group == "glibc" && reason !~ /fixed in the build/) || reason ~ /W5/) print id
      open = 0
    }
    {
      line = $0
      sub(/^[ \t]+/, "", line)
      sub(/[ \t\r]+$/, "", line)
    }
    line == "" { next }
    line ~ /^#/ {
      # A group comment: the first word after "---" is the group.
      if (line ~ /^#[ \t]*---[ \t]/) {
        section = line
        sub(/^#[ \t]*---[ \t]+/, "", section)
        sub(/[ \t].*/, "", section)
      }
      next
    }
    line ~ /^\[\[[ \t]*IgnoredVulns[ \t]*\]\]([ \t]*#.*)?$/ {
      close_entry()
      open = 1
      entries++
      start = FNR
      group = section
      id = ""
      reason = ""
      split("", seen)
      next
    }
    line ~ /^[A-Za-z0-9_-]+[ \t]*=/ {
      if (!open) reject("a key outside an [[IgnoredVulns]] entry")
      key = line
      sub(/[ \t]*=.*/, "", key)
      value = line
      sub(/^[A-Za-z0-9_-]+[ \t]*=[ \t]*/, "", value)
      if (key in seen) reject("the key " key " occurs twice in one entry")
      seen[key] = 1
      if (key == "id" || key == "reason") {
        if (value !~ /^"[^"\\]*"([ \t]*#.*)?$/)
          reject("the value of " key " is not a basic string on one line without an escape")
        sub(/^"/, "", value)
        sub(/"([ \t]*#.*)?$/, "", value)
        if (key == "id") {
          if (value !~ /^[A-Za-z0-9._:-]+$/) reject("the id \"" value "\" is not an advisory ID")
          id = value
        } else {
          reason = value
        }
      } else if (key == "effectiveUntil") {
        if (value !~ /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]([ \t]*#.*)?$/)
          reject("the value of effectiveUntil is not a date")
      } else {
        reject("the key " key " is not a key of an ignore entry")
      }
      next
    }
    { reject("the line is not a comment, an [[IgnoredVulns]] header, or a key of an ignore entry") }
    END {
      if (failed) exit 1
      close_entry()
      if (entries == 0) {
        print FILENAME ": no [[IgnoredVulns]] entry"
        exit 1
      }
    }' "$1")"; then
    printf '%s\n' "$ids"
    return 1
  fi
  missing=0
  for id in $ids; do
    # A row is the ID and at least one symbol pattern (NF >= 2).
    if ! printf '%s\n' "$table" | awk -v id="$id" '$1 == id && NF >= 2 { found = 1 } END { exit !found }'; then
      echo "$id rests on W5 but has no row with a symbol pattern in faulty_imports"
      missing=1
    fi
  done
  return "$missing"
}

database_password=image-check-web-password

# A failure may be the very leak this check detects. Never echo the log,
# including on an earlier failure before we have checked it.
fail() {
  echo "image-check-web: FAIL: $1" >&2
  exit 1
}

check_log_file() {
  # Pass both literal patterns on stdin, never in a process argument.
  if grep -F -q -f - "$1" <<EOF
$database_password
$auth_password
EOF
  then
    fail "the log holds a dummy secret"
  else
    [ "$?" -eq 1 ] || fail "could not check the log for secrets"
  fi
  lines="$(grep -c . "$1" || true)"
  [ "$lines" -gt 0 ] || fail "the log is empty"
  grep . "$1" | jq -e -R 'fromjson? // error("not JSON")' > /dev/null ||
    fail "a log line is not JSON"
  echo "log: $lines JSON lines, no dummy secret"
}

case "${1:-}" in
  log) auth_password=${WEB_TEST_DB_PASSWORD:?missing fixture password}; check_log_file "${2:?log needs a path}"; exit ;;
  imports) check_imports; exit ;;
  ignore-file) check_ignore_file "${2:?ignore-file needs a path}" "${3:-}"; exit ;;
  '') ;;
  *) echo "usage: $0 [log FILE | imports | ignore-file IGNORE_FILE [TABLE_FILE]]" >&2; exit 2 ;;
esac

name=web-image-check
auth_db="web-image-check-postgres-$$"
all_names="web-image-check web-image-check-init $auth_db"
tag=telemetry-web:check
host_port=18081
container_port=8080
base="http://127.0.0.1:$host_port"
# A fixed commit SHA of 40 lowercase hex digits; only the format matters.
sha=0123456789abcdef0123456789abcdef01234567
auth_password=$(openssl rand -hex 24)
budget_bytes=100000000
work="$(mktemp -d)"

cleanup() {
  for container in $all_names; do
    docker rm -f "$container" >/dev/null 2>&1 || true
  done
  rm -rf "$work"
}
trap cleanup EXIT

# docker exec runs as the USER of the image, 10001.
in_container() {
  docker exec "$name" "$@"
}

start_container() {
  DATABASE_URL="postgresql://telemetry_web:$database_password@127.0.0.1:1/neondb" \
  WEB_AUTH_DATABASE_URL="postgresql://neondb_owner:$auth_password@localhost:5432/neondb?sslrootcert=/tmp/auth-ca.crt" \
  docker run -d --name "$name" "$@" \
    --network "container:$auth_db" \
    --volume "$work/tls/ca.crt:/tmp/auth-ca.crt:ro" \
    -e PORT="$container_port" \
    -e RAILWAY_GIT_COMMIT_SHA="$sha" \
    -e DATABASE_URL -e WEB_AUTH_DATABASE_URL \
    -e WEB_PUBLIC_ORIGIN=https://tesla.calmdonut.com \
    "$tag" >/dev/null
}

# Waits until /health answers 200. $1 is the limit in seconds.
wait_for_health() {
  i=0
  until [ "$(curl -s -o /dev/null -w '%{http_code}' "$base/health" || true)" = 200 ]; do
    i=$((i + 1))
    [ "$i" -le "$1" ] || fail "/health does not answer 200 within $1 s"
    sleep 1
  done
}

# Requests a path. Writes the headers to $work/headers and the body to
# $work/body, and prints the status code. Extra arguments go to curl.
request() {
  path="$1"
  shift
  curl -s -D "$work/headers" -o "$work/body" -w '%{http_code}' "$@" "$base$path"
}

# The value of a response header of the last request (the name in any
# letter case), or nothing.
header() {
  tr -d '\r' < "$work/headers" | awk -v n="$1" '
    index($0, ":") { name = tolower(substr($0, 1, index($0, ":") - 1)); if (name == tolower(n)) { v = substr($0, index($0, ":") + 1); sub(/^[ \t]+/, "", v); print v } }'
}

expect_header() {
  value="$(header "$1")"
  [ "$value" = "$2" ] || fail "$3: $1 is '$value', expected '$2'"
}

check_security_headers() {
  expect_header Content-Security-Policy "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'" "$1"
  expect_header Strict-Transport-Security "max-age=31536000" "$1"
  expect_header X-Content-Type-Options nosniff "$1"
  expect_header Referrer-Policy no-referrer "$1"
  expect_header Permissions-Policy "geolocation=(), camera=(), microphone=()" "$1"
  expect_header Cross-Origin-Opener-Policy same-origin "$1"
  expect_header Cross-Origin-Resource-Policy same-origin "$1"
  expect_header X-Robots-Tag noindex "$1"
}

# docker stop sends SIGTERM to PID 1 and SIGKILL after 15 s.
check_sigterm() {
  start="$(date +%s)"
  docker stop -t 15 "$name" >/dev/null
  elapsed=$(($(date +%s) - start))
  code="$(docker inspect -f '{{.State.ExitCode}}' "$name")"
  [ "$code" = 0 ] || fail "exit code $code after SIGTERM, expected 0 (137 is the SIGKILL of docker stop)"
  [ "$elapsed" -lt 15 ] || fail "the shutdown took $elapsed s"
  echo "shutdown after SIGTERM: exit code $code in $elapsed s"
}

check_log() {
  docker logs "$name" > "$work/log" 2>&1
  check_log_file "$work/log"
}

echo "image-check-web: build"
docker build --pull -f webapp/Dockerfile -t "$tag" .
WEB_TEST_DB_PASSWORD=$auth_password scripts/test-postgres.sh web "$auth_db" "$work/tls" "$host_port"

echo "image-check-web: start"
started_at="$(date +%s)"
start_container
wait_for_health 30
echo "/health 200 after about $(($(date +%s) - started_at)) s"

echo "image-check-web: 1. PID 1, user, capabilities, libraries"
docker exec -i --user 10001:10001 "$name" sh -s < scripts/image-check-resolver.sh ||
  fail "repeat the resolver assessment for the web image"
[ "$(in_container cat /proc/1/cmdline | tr '\0' ' ')" = "/usr/local/bin/telemetry-web-server serve " ] ||
  fail "PID 1 is not telemetry-web-server serve"
status="$(in_container cat /proc/1/status)"
for field in Uid Gid; do
  value="$(printf '%s\n' "$status" | awk -v f="$field:" '$1 == f { print $2, $3, $4, $5 }')"
  [ "$value" = "10001 10001 10001 10001" ] || fail "the server has $field $value, not 10001"
done
for field in CapPrm CapEff; do
  value="$(printf '%s\n' "$status" | awk -v f="$field:" '$1 == f { print $2 }')"
  [ "$value" = 0000000000000000 ] || fail "the server has $field $value"
done
echo "server: Uid and Gid 10001, CapPrm and CapEff 0; not checked: $(printf '%s\n' "$status" | awk '$1 == "Groups:" || $1 == "CapBnd:" || $1 == "CapAmb:" || $1 == "NoNewPrivs:" { printf "%s ", $0 }')"
libraries="$(in_container ldd /usr/local/bin/telemetry-web-server | awk '{ print $1 }' | sed 's|^.*/||' | sort | tr '\n' ' ')"
echo "telemetry-web-server links: $libraries"
for library in $libraries; do
  case "$library" in
    linux-vdso.so.1 | libc.so.6 | libm.so.6 | libgcc_s.so.1 | ld-linux-x86-64.so.2) ;;
    *) fail "the server links $library, which docs/security/image-advisories.md does not list" ;;
  esac
done
docker cp "$name:/usr/local/bin/telemetry-web-server" "$work/server" > /dev/null
nm -D --undefined-only "$work/server" > "$work/imports"
check_imports < "$work/imports" > "$work/faulty" 2>&1 ||
  fail "$(tr '\n' ' ' < "$work/faulty")- repeat the glibc decision of docs/security/image-advisories.md (W4, W5)"
echo "telemetry-web-server imports none of the faulty glibc functions (W4, W5): $(grep -c . "$work/imports") imports checked"

echo "image-check-web: 2. /health"
[ "$(request /health)" = 200 ] || fail "/health does not answer 200"
jq -e --arg sha "$sha" '.status == "ok" and .version == $sha' "$work/body" > /dev/null ||
  fail "/health body: $(head -c 200 "$work/body")"
expect_header Cache-Control no-store /health
check_security_headers /health

echo "image-check-web: 3 and 6. / and a deep link"
for path in / /battery; do
  [ "$(request "$path")" = 200 ] || fail "$path does not answer 200"
  expect_header Content-Type "text/html; charset=utf-8" "$path"
  expect_header Cache-Control no-store "$path"
  check_security_headers "$path"
  # Vite writes the element as <meta ... />.
  grep -q "<meta name=\"telemetry-version\" content=\"$sha\"" "$work/body" ||
    fail "$path has no version meta with the commit SHA"
  if grep -q __TELEMETRY_VERSION__ "$work/body"; then
    fail "$path holds the version placeholder"
  fi
done
request / > /dev/null
asset="$(grep -o '/assets/[^"]*\.js' "$work/body" | head -1)"
[ -n "$asset" ] || fail "index.html names no JavaScript asset"
[ "$(request /robots.txt)" = 200 ] || fail "/robots.txt does not answer 200"
[ "$(cat "$work/body")" = "$(printf 'User-agent: *\nDisallow: /')" ] ||
  fail "/robots.txt does not disallow every path"

echo "image-check-web: 3 and 4. unknown /api/ path"
[ "$(request /api/v1/nope)" = 404 ] || fail "/api/v1/nope does not answer 404"
expect_header Content-Type application/problem+json /api/v1/nope
expect_header Cache-Control no-store /api/v1/nope
check_security_headers /api/v1/nope
jq -e '.code == "not_found" and .status == 404' "$work/body" > /dev/null ||
  fail "/api/v1/nope body: $(head -c 200 "$work/body")"

echo "image-check-web: 4. the session API without a cookie"
[ "$(request /api/v1/session)" = 401 ] || fail "/api/v1/session does not answer 401"
expect_header Content-Type application/problem+json /api/v1/session
jq -e '.code == "unauthenticated" and .status == 401' "$work/body" > /dev/null ||
  fail "/api/v1/session body: $(head -c 200 "$work/body")"

[ "$(request /api/v1/session -H 'Origin: https://tesla.calmdonut.com' -H 'Content-Type: application/json' --data '{}')" = 405 ] ||
  fail "the retired password method did not return 405"
[ "$(request /api/v1/pair -H 'Origin: https://tesla.calmdonut.com' -H 'Content-Type: application/json' --data '{}')" = 200 ] ||
  fail "the server cannot read the empty login store"
jq -e '. == {"pair":null}' "$work/body" >/dev/null || fail "expected recovery only before enrollment"
case "$(request /test-only/auth/recovery -X POST)" in
  404|405) ;;
  *) fail "unexpected response from test recovery path" ;;
esac

echo "image-check-web: 5. missing asset"
[ "$(request /assets/nope.js)" = 404 ] || fail "/assets/nope.js does not answer 404"
if grep -q 'telemetry-version' "$work/body"; then
  fail "/assets/nope.js answers with the index.html body"
fi

echo "image-check-web: 3 and 7. asset $asset"
[ "$(request "$asset" -H 'Accept-Encoding: gzip')" = 200 ] || fail "$asset does not answer 200"
expect_header Content-Encoding gzip "$asset with gzip"
expect_header Cache-Control "public, max-age=31536000, immutable" "$asset"
check_security_headers "$asset"
gzip -t "$work/body" || fail "$asset with Content-Encoding gzip is not gzip data"
[ "$(request "$asset")" = 200 ] || fail "$asset without gzip does not answer 200"
[ -z "$(header Content-Encoding)" ] || fail "$asset has a Content-Encoding without Accept-Encoding"
echo "asset: gzip when accepted, plain otherwise"

echo "image-check-web: 8. log"
check_log

echo "image-check-web: 9. SIGTERM"
check_sigterm
check_log

echo "image-check-web: 10. a container with an init as PID 1 (docker run --init)"
name=web-image-check-init
start_container --init
wait_for_health 30
server="$(in_container sh -c 'for d in /proc/[0-9]*; do case "$(tr "\0" " " < "$d/cmdline" 2>/dev/null)" in "/usr/local/bin/telemetry-web-server serve ") echo "${d#/proc/}";; esac; done')"
[ -n "$server" ] || fail "the server does not run under the init"
[ "$server" != 1 ] || fail "the server is PID 1 under an init"
[ "$(in_container awk '/^PPid:/ { print $2 }' "/proc/$server/status")" = 1 ] ||
  fail "the parent of the server is not the init"
echo "the server is PID $server, a child of PID 1"
check_sigterm
check_log

echo "image-check-web: 11. image size"
size="$(docker save "$tag" | gzip -c | wc -c | tr -d ' ')"
echo "compressed image size: $size bytes (budget $budget_bytes)"
[ "$size" -le "$budget_bytes" ] || fail "the compressed image is $size bytes, above the budget of $budget_bytes"

echo "image-check-web: PASS"
