#!/bin/sh
# Tests the cleanup and database selection rules with stub programs.
# No real container starts: stubs of `container` and `docker` on PATH log
# each call.
#
# 1. A `name` and a `dir` from the environment of the caller never reach a
#    delete, also when the run stops early (a failed openssl).
# 2. A run that fails to start removes its own temporary directory.
# 3. The clean-up of a gone owner removes only a container with the label
#    of this project, and only a run directory with the name form of the
#    script.
#
# 4. A stopped service of Apple `container` is started, without a question.
# 5. A service that a sandbox blocks is not started, and the failure names
#    the sandbox.
#
# 6. SQLx refuses a remote target even when it is marked as a test.
# 7. The Neon launcher checks branch eligibility and selects an independent host.
#
# 8. Without Apple `container`, the script uses Docker with the same
#    clean-up rules, and tries another port when one is taken.
# 9. Without a container tool, the failure names both tools.
#
# `mise run checks` runs this script. It needs jq and openssl.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd -P)
script="$root/scripts/test-postgres.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin" "$work/tmp"
log="$work/calls.log"
real_openssl=$(command -v openssl)
failures=0

fail() {
  echo "test-postgres-test: FAIL: $*" >&2
  failures=$((failures + 1))
}

# The stub `container`. STUB_LIST is the JSON of `container list`; `run`
# always fails, so no test passes the start. STUB_SERVICE is the state of
# the service: `stopped` until a `system start` (the stub then writes
# STUB_STARTED), or `blocked` by a sandbox.
cat > "$work/bin/container" << 'EOF'
#!/bin/sh
echo "container $*" >> "$STUB_LOG"
case $1 in
  --version) echo "container CLI version 1.7.1 (build: release)" ;;
  system)
    case ${STUB_SERVICE:-running} in
      blocked)
        echo "Error: The operation couldn’t be completed. Operation not permitted" >&2
        exit 1 ;;
      stopped)
        if [ "$2" = start ]; then : > "$STUB_STARTED"; exit 0; fi
        [ -e "$STUB_STARTED" ] || { echo "Error: the service is not running" >&2; exit 1; } ;;
    esac ;;
  list) printf '%s\n' "${STUB_LIST:-[]}" ;;
  delete) exit 0 ;;
  run) echo "stub: run refused" >&2; exit 1 ;;
  *) exit 0 ;;
esac
EOF
# The stub `openssl` fails when STUB_OPENSSL_FAIL is set.
cat > "$work/bin/openssl" << EOF
#!/bin/sh
[ -z "\${STUB_OPENSSL_FAIL:-}" ] || exit 1
exec "$real_openssl" "\$@"
EOF
# The stub `docker`. STUB_CONTAINERS is a file with one line for each
# labelled container, in the form that the script asks of `docker ps`.
# `run` leaves its container behind and fails, as Docker does when the
# port is taken.
cat > "$work/bin/docker" << 'EOF'
#!/bin/sh
echo "docker $*" >> "$STUB_LOG"
case $1 in
  version) echo 29.8.2 ;;
  ps)
    case $* in *'--filter label=telemetry.test-postgres '*) cat "$STUB_CONTAINERS" ;; *) exit 1 ;; esac ;;
  rm)
    for name; do :; done
    awk -F '\t' -v n="$name" '$1 != n' "$STUB_CONTAINERS" > "$STUB_CONTAINERS.new"
    mv "$STUB_CONTAINERS.new" "$STUB_CONTAINERS" ;;
  run)
    while [ $# -gt 0 ]; do
      case $1 in
        --name) name=$2 ;;
        --label) case $2 in telemetry.test-postgres=*) owner=${2#*=} ;; esac ;;
      esac
      shift
    done
    printf '%s\tcreated\t%s\t-\n' "$name" "$owner" >> "$STUB_CONTAINERS"
    echo "Bind for 127.0.0.1:10000 failed: port is already allocated" >&2
    exit 125 ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$work/bin/container" "$work/bin/docker" "$work/bin/openssl"

run_script() {
  : > "$log"
  env PATH="$work/bin:$PATH" STUB_LOG="$log" TMPDIR="$work/tmp" \
    TEST_POSTGRES_SERVER= "$@" sh "$script" local -- true > "$work/out.log" 2>&1 && return 1
  return 0
}

# 1. Inherited name and dir, early stop.
foreign_dir="$work/foreign-dir"
mkdir "$foreign_dir"
run_script name=foreign-container dir="$foreign_dir" STUB_OPENSSL_FAIL=1 ||
  fail "case 1: the run did not fail"
if grep -q 'foreign-container' "$log"; then fail "case 1: a call names the inherited container"; fi
[ -d "$foreign_dir" ] || fail "case 1: the inherited directory was removed"

# 2. A failed start removes the directory of the run.
run_script name=foreign-container dir="$foreign_dir" || fail "case 2: the run did not fail"
if grep -q 'delete.*foreign-container' "$log"; then fail "case 2: a delete names the inherited container"; fi
[ -d "$foreign_dir" ] || fail "case 2: the inherited directory was removed"
if ls "$work/tmp" | grep -q '^telemetry-test-postgres\.'; then
  fail "case 2: the run directory stays"
fi

# 3. A gone owner (PID 1 with another start time): only labelled
#    containers are deleted, and only a run directory of the script form.
stale_dir="$work/tmp/telemetry-test-postgres.abc123"
other_dir="$work/other"
mkdir "$stale_dir" "$other_dir"
list=$(jq -n --arg s "$stale_dir" --arg o "$other_dir" '[
  {configuration: {id: "ours-stale", labels: {"telemetry.test-postgres": "1@gone", "telemetry.test-postgres.dir": $s}}, status: {state: "running"}},
  {configuration: {id: "ours-other-dir", labels: {"telemetry.test-postgres": "1@gone", "telemetry.test-postgres.dir": $o}}, status: {state: "running"}},
  {configuration: {id: "not-ours", labels: {"other.project": "1@gone"}}, status: {state: "running"}}
]')
run_script STUB_LIST="$list" || fail "case 3: the run did not fail"
grep -q 'delete --force ours-stale$' "$log" || fail "case 3: the stale container was not deleted"
grep -q 'delete --force ours-other-dir$' "$log" || fail "case 3: the second stale container was not deleted"
if grep -q 'not-ours' "$log"; then fail "case 3: a call names the container of another project"; fi
[ ! -e "$stale_dir" ] || fail "case 3: the run directory of the stale container stays"
[ -d "$other_dir" ] || fail "case 3: a directory outside the name form was removed"

# 4. A stopped service: the script starts it and goes on to the run.
run_script STUB_SERVICE=stopped STUB_STARTED="$work/started" || fail "case 4: the run did not fail"
grep -q '^container system start --enable-kernel-install$' "$log" ||
  fail "case 4: the stopped service was not started without a question"
grep -q '^container run ' "$log" || fail "case 4: the run did not continue after the start"
if grep -q '^docker ' "$log"; then fail "case 4: Docker was used although Apple container is installed"; fi

# 5. A blocked service: no start, and the failure names the sandbox.
run_script STUB_SERVICE=blocked || fail "case 5: the run did not fail"
if grep -q 'system start' "$log"; then fail "case 5: the script tried to start a blocked service"; fi
grep -q 'sandbox blocks' "$work/out.log" || fail "case 5: the failure does not name the sandbox"

# 6. Refuse remote and redirected connections before starting SQLx.
printf '#!/bin/sh\nexit 1\n' > "$work/bin/cargo"
chmod +x "$work/bin/cargo"
for target in 'db.example.com/neondb?sslmode=verify-full' \
  'localhost:12345/neondb?sslrootcert=/tmp/ca.crt&host=db.example.com'; do
  if PATH="$work/bin:$PATH" TEST_POSTGRES_LOCAL_TARGET="$target" \
    TEST_DATABASE_URL="postgresql://neondb_owner:$(printf '%048d' 1)@$target" \
    sh "$root/scripts/sqlx-metadata.sh" check >"$work/out.log" 2>&1 ||
    ! grep -q 'expected the isolated local test database' "$work/out.log"; then
    fail "SQLx did not reject a non-local target"
  fi
done

# 7. The approved compute comes from Neon metadata, never from the input URL.
cat > "$work/bin/neon" <<'EOF'
#!/bin/sh
case "$1" in
  branches) printf '{"project_id":"synthetic","name":"test","default":%s,"primary":false,"protected":false,"id":"br-test"}\n' "$STUB_DEFAULT" ;;
  postgres) echo '[{"type":"read_write","branch_id":"br-test","host":"ep-fixture.example.neon.tech"}]' ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$work/bin/neon"
check_branch() {
  PATH="$work/bin:$PATH" NEON_PROJECT_ID=synthetic NEON_TEST_DATABASE_URL=fixture STUB_DEFAULT=$1 \
    sh "$root/scripts/with-neon-test.sh" sh -c 'test "$TEST_NEON_HOST" = "ep-fixture.example.neon.tech"'
}
check_branch false || fail "the separate test branch was not selected"
if check_branch true 2>/dev/null; then fail "the default branch was accepted"; fi

# 8. Docker only. The PATH has just the tools of the script, so that an
#    installed Apple `container` stays out of sight.
mkdir "$work/docker-bin" "$work/no-runtime-bin"
for tool in awk cat cut chmod dirname env grep jq mkdir mktemp mv od openssl ps rm sed seq sh shasum sleep tr true; do
  ln -s "$(command -v "$tool")" "$work/no-runtime-bin/$tool"
done
ln -s "$work/bin/docker" "$work/docker-bin/docker"
run_with_path() { # $1 = PATH
  : > "$log"
  env PATH="$1" STUB_LOG="$log" STUB_CONTAINERS="$work/containers" TMPDIR="$work/tmp" \
    TEST_POSTGRES_SERVER= sh "$script" local -- true > "$work/out.log" 2>&1 && return 1
  return 0
}
mkdir "$stale_dir"
{
  printf 'ours-stale\trunning\t1@gone\t%s\n' "$stale_dir"
  printf 'ours-other-dir\trunning\t1@gone\t%s\n' "$other_dir"
  printf 'ours-unclear\trunning\tunclear\t-\n'
} > "$work/containers"
run_with_path "$work/docker-bin:$work/no-runtime-bin" || fail "case 8: the run did not fail"
[ "$(cut -f 1 "$work/containers")" = ours-unclear ] ||
  fail "case 8: the containers after the run are not just the one with an unclear owner"
[ ! -e "$stale_dir" ] || fail "case 8: the run directory of the stale container stays"
[ -d "$other_dir" ] || fail "case 8: a directory outside the name form was removed"
if ls "$work/tmp" | grep -q '^telemetry-test-postgres\.'; then fail "case 8: the run directory stays"; fi
[ "$(grep -c '^docker run ' "$log")" -eq 20 ] || fail "case 8: a taken port did not lead to another try"

# 9. No container tool.
run_with_path "$work/no-runtime-bin" || fail "case 9: the run did not fail"
grep -q 'Apple container.*Docker' "$work/out.log" || fail "case 9: the failure does not name the tools"

if [ "$failures" -ne 0 ]; then
  cat "$work/out.log" >&2
  exit 1
fi
echo "test-postgres-test: 9 cases passed"
