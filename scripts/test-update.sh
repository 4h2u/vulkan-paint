#!/usr/bin/env bash
# Exercise update.sh without a Cargo build and without touching the user's
# real install prefix. Every mutating invocation runs a copy of update.sh
# inside a temporary git checkout whose install.sh is a stub.
set -u

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SOURCE_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
SOURCE_UPDATE="$SOURCE_ROOT/update.sh"
FAILURES=0
TMP_ROOT=""

if [ ! -f "$SOURCE_UPDATE" ]; then
    echo "missing $SOURCE_UPDATE" >&2
    exit 1
fi

TMP_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-update-test.XXXXXX")
export GIT_CONFIG_GLOBAL="$TMP_ROOT/gitconfig"
export GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME="Update Test"
export GIT_AUTHOR_EMAIL="update-test@example.com"
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME"
export GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
: > "$GIT_CONFIG_GLOBAL"

REAL_HOME=${HOME:-}
REAL_SETTINGS=""
REAL_BINARY=""
REAL_SETTINGS_STAMP=""
REAL_BINARY_STAMP=""
if [ -n "$REAL_HOME" ]; then
    REAL_SETTINGS="$REAL_HOME/.config/vpaint/settings.json"
    REAL_BINARY="$REAL_HOME/.local/lib/vpaint/vpaint"
    if [ -e "$REAL_SETTINGS" ] || [ -L "$REAL_SETTINGS" ]; then
        REAL_SETTINGS_STAMP=$(stat -c '%F %Y %s' -- "$REAL_SETTINGS" 2>/dev/null || true)
    fi
    if [ -e "$REAL_BINARY" ] || [ -L "$REAL_BINARY" ]; then
        REAL_BINARY_STAMP=$(stat -c '%F %Y %s' -- "$REAL_BINARY" 2>/dev/null || true)
    fi
fi

cleanup() {
    if [ -n "$TMP_ROOT" ] && [ -d "$TMP_ROOT" ]; then
        rm -rf -- "$TMP_ROOT"
    fi
}
trap cleanup EXIT

pass() {
    printf 'PASS %s\n' "$1"
}

fail_test() {
    printf 'FAIL %s\n' "$1" >&2
    if [ -n "${2:-}" ]; then
        printf '%s\n' "$2" >&2
    fi
    FAILURES=$((FAILURES + 1))
}

run_test() {
    local name=$1
    local status
    shift
    printf '== %s ==\n' "$name"
    set +e
    (
        set -euo pipefail
        "$@"
    )
    status=$?
    set -e
    if [ "$status" -eq 0 ]; then
        pass "$name"
    else
        fail_test "$name" "exit $status"
    fi
}

assert_eq() {
    local got=$1
    local expected=$2
    local message=$3
    if [ "$got" != "$expected" ]; then
        printf '  %s\n  got: [%s]\n  expected: [%s]\n' "$message" "$got" "$expected" >&2
        return 1
    fi
}

assert_contains() {
    local haystack=$1
    local needle=$2
    local message=$3
    case "$haystack" in
        *"$needle"*) return 0 ;;
    esac
    printf '  %s\n  missing: [%s]\n  in: [%s]\n' "$message" "$needle" "$haystack" >&2
    return 1
}

assert_not_contains() {
    local haystack=$1
    local needle=$2
    local message=$3
    case "$haystack" in
        *"$needle"*)
            printf '  %s\n  unexpected: [%s]\n' "$message" "$needle" >&2
            return 1
            ;;
    esac
}

run_capture() {
    CAP_STATUS=0
    CAP_OUT=""
    CAP_ERR=""
    local out_file err_file
    out_file=$(mktemp "$TMP_ROOT/out.XXXXXX")
    err_file=$(mktemp "$TMP_ROOT/err.XXXXXX")
    set +e
    "$@" >"$out_file" 2>"$err_file"
    CAP_STATUS=$?
    set -e
    CAP_OUT=$(cat -- "$out_file")
    CAP_ERR=$(cat -- "$err_file")
    rm -f -- "$out_file" "$err_file"
}

git_commit() {
    local repo=$1
    local message=$2
    shift 2
    git -C "$repo" add -- "$@"
    git -C "$repo" \
        -c user.name="$GIT_AUTHOR_NAME" \
        -c user.email="$GIT_AUTHOR_EMAIL" \
        -c commit.gpgsign=false \
        commit -m "$message" >/dev/null
}

write_stub_installer() {
    local path=$1
    cat > "$path" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
: "${VPAINT_TEST_LOG:?}"
printf 'invoked\n' >> "$VPAINT_TEST_LOG"
if [ -z "${PREFIX:-}" ] || [ "$PREFIX" = "/" ]; then
    echo "stub install: bad prefix" >&2
    exit 2
fi
repo=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo=$(realpath -e -- "$repo")
commit=$(git -C "$repo" rev-parse HEAD)
mkdir -p -- "$PREFIX/lib/vpaint" "$PREFIX/bin" \
    "$PREFIX/share/vpaint/plugins" "$PREFIX/share/applications"
printf '%s\n' "$commit" > "$PREFIX/lib/vpaint/vpaint"
chmod 0755 -- "$PREFIX/lib/vpaint/vpaint"
ln -sfn "../lib/vpaint/vpaint" "$PREFIX/bin/vpaint"
printf 'plugin\n' > "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
chmod 0755 -- "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
printf '[Desktop Entry]\nType=Application\nExec=vpaint %%F\n' \
    > "$PREFIX/share/applications/vpaint.desktop"
cp -- "$repo/update.sh" "$PREFIX/lib/vpaint/update.sh"
chmod 0755 -- "$PREFIX/lib/vpaint/update.sh"
printf '%s\n' "$repo" > "$PREFIX/lib/vpaint/source-checkout"
EOF
    chmod 755 -- "$path"
}

write_failing_installer() {
    local path=$1
    cat > "$path" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
: "${VPAINT_TEST_LOG:?}"
printf 'invoked\n' >> "$VPAINT_TEST_LOG"
mkdir -p -- "$PREFIX/lib/vpaint"
printf 'broken\n' > "$PREFIX/lib/vpaint/vpaint"
chmod 0755 -- "$PREFIX/lib/vpaint/vpaint"
exit 1
EOF
    chmod 755 -- "$path"
}

write_launch_installer() {
    local path=$1
    cat > "$path" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
: "${VPAINT_TEST_LOG:?}"
printf 'invoked\n' >> "$VPAINT_TEST_LOG"
repo=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo=$(realpath -e -- "$repo")
mkdir -p -- "$PREFIX/lib/vpaint" "$PREFIX/bin" \
    "$PREFIX/share/vpaint/plugins" "$PREFIX/share/applications"
cat > "$PREFIX/lib/vpaint/vpaint" <<'LAUNCH'
#!/bin/sh
printf 'launched\n' >> "${VPAINT_TEST_RUN_LOG:?}"
exit 0
LAUNCH
chmod 0755 -- "$PREFIX/lib/vpaint/vpaint"
ln -sfn "../lib/vpaint/vpaint" "$PREFIX/bin/vpaint"
printf 'plugin\n' > "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
chmod 0755 -- "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
printf '[Desktop Entry]\nType=Application\nExec=vpaint %%F\n' \
    > "$PREFIX/share/applications/vpaint.desktop"
cp -- "$repo/update.sh" "$PREFIX/lib/vpaint/update.sh"
chmod 0755 -- "$PREFIX/lib/vpaint/update.sh"
printf '%s\n' "$repo" > "$PREFIX/lib/vpaint/source-checkout"
EOF
    chmod 755 -- "$path"
}

new_case() {
    CASE_DIR=$(mktemp -d "$TMP_ROOT/case.XXXXXX")
    CASE_REPO="$CASE_DIR/repo"
    CASE_HOME="$CASE_DIR/home"
    CASE_PREFIX="$CASE_DIR/prefix"
    CASE_LOG="$CASE_DIR/install.log"
    CASE_SETTINGS="$CASE_HOME/.config/vpaint/settings.json"
    mkdir -p -- "$CASE_REPO" "$CASE_HOME/.config/vpaint"
    printf 'settings-canary\n' > "$CASE_SETTINGS"
    CASE_SETTINGS_SUM=$(sha256sum -- "$CASE_SETTINGS" | awk '{ print $1; exit }')
    cp -- "$SOURCE_UPDATE" "$CASE_REPO/update.sh"
    chmod 755 -- "$CASE_REPO/update.sh"
    write_stub_installer "$CASE_REPO/install.sh"
    cat > "$CASE_REPO/Cargo.toml" <<'EOF'
[workspace.package]
version = "0.1.0"
EOF
    printf 'target/\n' > "$CASE_REPO/.gitignore"
    printf 'notes\n' > "$CASE_REPO/notes.txt"
    git -C "$CASE_REPO" init -b master >/dev/null
    git_commit "$CASE_REPO" "initial" update.sh install.sh Cargo.toml .gitignore notes.txt
    : > "$CASE_LOG"
}

settings_unchanged() {
    local sum
    [ -f "$CASE_SETTINGS" ] && [ ! -L "$CASE_SETTINGS" ] || return 1
    sum=$(sha256sum -- "$CASE_SETTINGS" | awk '{ print $1; exit }')
    [ "$sum" = "$CASE_SETTINGS_SUM" ]
}

invoke() {
    env \
        HOME="$CASE_HOME" \
        XDG_CONFIG_HOME="$CASE_HOME/.config" \
        VPAINT_TEST_LOG="$CASE_LOG" \
        VPAINT_TEST_RUN_LOG="${CASE_RUN_LOG:-$CASE_DIR/run.log}" \
        "$@"
}

log_count() {
    if [ ! -f "$CASE_LOG" ]; then
        printf '0\n'
        return 0
    fi
    wc -l < "$CASE_LOG" | awk '{ print $1; exit }'
}

marker_field() {
    local key=$1
    local file="$CASE_PREFIX/lib/vpaint/installed.marker"
    [ -f "$file" ] && [ ! -L "$file" ] || return 1
    awk -F= -v k="$key" '$1 == k { print substr($0, index($0, "=") + 1); exit }' "$file"
}

add_origin() {
    local bare="$CASE_DIR/origin.git"
    git init --bare -b master "$bare" >/dev/null
    git -C "$CASE_REPO" remote add origin "$bare"
    git -C "$CASE_REPO" config protocol.file.allow always
    git -C "$CASE_REPO" push -u origin master >/dev/null
}

advance_origin() {
    local message=$1
    local work="$CASE_DIR/advance"
    rm -rf -- "$work"
    git clone "$CASE_DIR/origin.git" "$work" >/dev/null
    git -C "$work" config protocol.file.allow always
    printf '%s\n' "$message" >> "$work/notes.txt"
    git_commit "$work" "$message" notes.txt
    git -C "$work" push origin HEAD:master >/dev/null
}

test_static_contract() {
    bash -n -- "$SOURCE_UPDATE"
    [ -x "$SOURCE_UPDATE" ]
    local forbidden
    forbidden=$(grep -n -E '(^|[[:space:]])(sudo|curl|wget|eval)([[:space:]]|$)|git[[:space:]]+(reset|stash|clean|pull|rebase)|rm[[:space:]]+-rf' "$SOURCE_UPDATE" || true)
    if [ -n "$forbidden" ]; then
        printf 'forbidden pattern:\n%s\n' "$forbidden" >&2
        return 1
    fi
    grep -q 'set -euo pipefail' "$SOURCE_UPDATE"
    grep -q 'EUID' "$SOURCE_UPDATE"
    grep -q -- '--ff-only' "$SOURCE_UPDATE"
    if grep -n ' merge ' "$SOURCE_UPDATE" | grep -v 'merge-base' | grep -v -- '--ff-only'; then
        echo "git merge without --ff-only" >&2
        return 1
    fi
    grep -q 'installed.marker' "$SOURCE_ROOT/scripts/uninstall-local.sh"
    grep -q 'BIN_NAME.prev' "$SOURCE_ROOT/scripts/uninstall-local.sh"
}

test_help_and_usage() {
    run_capture "$SOURCE_UPDATE" --help
    assert_eq "$CAP_STATUS" "0" "help exit"
    assert_contains "$CAP_OUT" "Usage:" "help usage"
    assert_contains "$CAP_OUT" "--check" "help check"
    assert_contains "$CAP_OUT" "--no-pull" "help no-pull"
    assert_contains "$CAP_OUT" "--force" "help force"
    assert_contains "$CAP_OUT" "--rollback" "help rollback"
    assert_contains "$CAP_OUT" "--run" "help run"
    assert_contains "$CAP_OUT" "--prefix" "help prefix"
    assert_contains "$CAP_OUT" "git" "help git"
    assert_contains "$CAP_OUT" "release" "help limitation"
    assert_contains "$CAP_OUT" "status:" "help status"
    assert_contains "$CAP_OUT" "Exit codes:" "help exits"
    run_capture env PREFIX=/ "$SOURCE_UPDATE" --help
    assert_eq "$CAP_STATUS" "0" "help ignores bad PREFIX"
    run_capture "$SOURCE_UPDATE" --definitely-unknown
    assert_eq "$CAP_STATUS" "2" "unknown exit"
    assert_contains "$CAP_ERR" "unknown argument" "unknown message"
    run_capture "$SOURCE_UPDATE" --prefix
    assert_eq "$CAP_STATUS" "2" "missing prefix exit"
    run_capture "$SOURCE_UPDATE" --check --rollback
    assert_eq "$CAP_STATUS" "2" "conflicting flags"
    run_capture "$SOURCE_UPDATE" --check --force
    assert_eq "$CAP_STATUS" "2" "check plus force"
    run_capture "$SOURCE_UPDATE" --check --run
    assert_eq "$CAP_STATUS" "2" "check plus run"
    run_capture env PREFIX=/ "$SOURCE_UPDATE" --no-pull
    assert_eq "$CAP_STATUS" "2" "root prefix"
    assert_contains "$CAP_ERR" "root directory" "root prefix message"
    assert_not_contains "$CAP_OUT" "[update] Fetching" "root prefix must not fetch"
    assert_not_contains "$CAP_ERR" "[update] Fetching" "root prefix must not fetch on stderr"
}

test_non_git_refusal() {
    new_case
    local bare="$CASE_DIR/not-a-repo"
    mkdir -p -- "$bare"
    cp -- "$SOURCE_UPDATE" "$bare/update.sh"
    chmod 755 -- "$bare/update.sh"
    run_capture invoke "$bare/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "non-git exit"
    assert_contains "$CAP_ERR" "git" "non-git mentions git"
    assert_contains "$CAP_ERR" "release" "non-git mentions the limitation"
    [ ! -e "$CASE_PREFIX/lib/vpaint/vpaint" ]
    settings_unchanged
}

test_dirty_tree_refusal() {
    new_case
    printf 'local edit\n' >> "$CASE_REPO/notes.txt"
    local before
    before=$(git -C "$CASE_REPO" rev-parse HEAD)
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "dirty tracked exit"
    assert_contains "$CAP_ERR" "local change" "dirty message"
    assert_contains "$(cat -- "$CASE_REPO/notes.txt")" "local edit" "edit preserved"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$before" "HEAD unchanged"
    assert_eq "$(log_count)" "0" "installer not called"
    [ ! -d "$CASE_REPO/.git/rebase-merge" ]
    [ ! -e "$CASE_REPO/.git/MERGE_HEAD" ]
    git -C "$CASE_REPO" checkout -- notes.txt
    printf 'untracked\n' > "$CASE_REPO/local-notes.txt"
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "untracked exit"
    [ -f "$CASE_REPO/local-notes.txt" ]
    assert_eq "$(log_count)" "0" "installer still not called"
    rm -f -- "$CASE_REPO/local-notes.txt"
    mkdir -p -- "$CASE_REPO/target"
    printf 'ignored\n' > "$CASE_REPO/target/foo"
    run_capture invoke "$CASE_REPO/update.sh" --check --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "ignored file does not block check"
    assert_contains "$CAP_OUT" "working_tree: clean" "ignored files are clean"
    assert_contains "$CAP_OUT" "status: not-installed" "check before install"
    settings_unchanged
}

test_install_up_to_date_force_and_check() {
    new_case
    add_origin
    local head
    head=$(git -C "$CASE_REPO" rev-parse HEAD)
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "first install exit"
    assert_contains "$CAP_OUT" "status: updated" "first install status"
    assert_eq "$(log_count)" "1" "installer called once"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$head" "binary records commit"
    [ -f "$CASE_PREFIX/lib/vpaint/vpaint" ] && [ ! -L "$CASE_PREFIX/lib/vpaint/vpaint" ]
    [ -L "$CASE_PREFIX/bin/vpaint" ]
    assert_eq "$(marker_field commit)" "$head" "marker commit"
    assert_eq "$(marker_field version)" "0.1.0" "marker version"
    [ ! -d "$CASE_HOME/.local" ]
    [ -z "$(git -C "$CASE_REPO" status --porcelain)" ]
    settings_unchanged
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "up-to-date exit"
    assert_contains "$CAP_OUT" "status: up-to-date" "up-to-date status"
    assert_eq "$(log_count)" "1" "up-to-date skips installer"
    run_capture invoke "$CASE_REPO/update.sh" --check --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "check exit"
    assert_contains "$CAP_OUT" "status: up-to-date" "check up-to-date"
    assert_contains "$CAP_OUT" "source_commit: $head" "check source"
    assert_contains "$CAP_OUT" "installed_commit: $head" "check installed"
    assert_contains "$CAP_OUT" "limitation:" "check limitation"
    assert_eq "$(log_count)" "1" "check does not install"
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --force --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "force exit"
    assert_contains "$CAP_OUT" "status: updated" "force status"
    assert_eq "$(log_count)" "2" "force reinstalls"
    [ -f "$CASE_PREFIX/lib/vpaint/vpaint.prev" ] && [ ! -L "$CASE_PREFIX/lib/vpaint/vpaint.prev" ]
    settings_unchanged
}

test_check_reports_upstream_without_building() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local before
    before=$(git -C "$CASE_REPO" rev-parse HEAD)
    advance_origin "upstream change"
    local calls
    calls=$(log_count)
    run_capture invoke "$CASE_REPO/update.sh" --check --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "check available exit"
    assert_contains "$CAP_OUT" "status: update-available" "update available"
    assert_contains "$CAP_OUT" "source_state: behind" "source behind"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$before" "check does not fast-forward"
    assert_eq "$(log_count)" "$calls" "check does not build"
    [ ! -e "$CASE_REPO/.git/MERGE_HEAD" ]
    settings_unchanged
}

test_installed_update_helper_uses_source_override() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local head copy
    head=$(git -C "$CASE_REPO" rev-parse HEAD)
    copy="$CASE_DIR/installed-update.sh"
    cp -- "$CASE_REPO/update.sh" "$copy"
    chmod 755 -- "$copy"
    run_capture invoke env VPAINT_UPDATE_SOURCE="$CASE_REPO" "$copy" \
        --check --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "installed helper check exit"
    assert_contains "$CAP_OUT" "status: up-to-date" "installed helper check status"
    assert_contains "$CAP_OUT" "source_commit: $head" "installed helper source override"
    settings_unchanged
}

test_local_commits_are_update_available() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local old
    old=$(git -C "$CASE_REPO" rev-parse HEAD)
    printf 'local work\n' >> "$CASE_REPO/notes.txt"
    git_commit "$CASE_REPO" "local ahead" notes.txt
    local new
    new=$(git -C "$CASE_REPO" rev-parse HEAD)
    run_capture invoke "$CASE_REPO/update.sh" --check --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "local ahead check exit"
    assert_contains "$CAP_OUT" "status: update-available" "local commit is an update"
    assert_contains "$CAP_OUT" "source_state: ahead" "local source ahead"
    assert_contains "$CAP_OUT" "source_commit: $new" "local source commit"
    assert_contains "$CAP_OUT" "installed_commit: $old" "installed remains old"
    settings_unchanged
}

test_fast_forward_update() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local old
    old=$(git -C "$CASE_REPO" rev-parse HEAD)
    advance_origin "ff commit"
    local new
    new=$(git -C "$CASE_DIR/advance" rev-parse HEAD)
    run_capture invoke "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "ff update exit"
    assert_contains "$CAP_OUT" "status: updated" "ff updated"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$new" "fast-forwarded"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$new" "binary is new commit"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint.prev")" "$old" "backup is previous commit"
    [ ! -L "$CASE_PREFIX/lib/vpaint/vpaint.prev" ]
    assert_eq "$(marker_field commit)" "$new" "marker advanced"
    [ -z "$(git -C "$CASE_REPO" status --porcelain)" ]
    settings_unchanged
    [ ! -d "$CASE_HOME/.local" ]
}

test_master_fallback_and_missing_upstream() {
    new_case
    add_origin
    git -C "$CASE_REPO" branch --unset-upstream
    advance_origin "fallback commit"
    local new
    new=$(git -C "$CASE_DIR/advance" rev-parse HEAD)
    run_capture invoke "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "master fallback exit"
    assert_contains "$CAP_OUT" "origin/master" "fallback mentioned"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$new" "fallback fast-forward"
    git -C "$CASE_REPO" checkout -b feature >/dev/null
    git -C "$CASE_REPO" branch --unset-upstream >/dev/null 2>&1 || true
    local feature_head
    feature_head=$(git -C "$CASE_REPO" rev-parse HEAD)
    local calls
    calls=$(log_count)
    run_capture invoke "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "feature without upstream"
    assert_contains "$CAP_ERR" "no upstream" "upstream message"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$feature_head" "feature HEAD unchanged"
    assert_eq "$(log_count)" "$calls" "no install without upstream"
    settings_unchanged
}

test_diverged_and_fetch_failure() {
    new_case
    add_origin
    printf 'local\n' >> "$CASE_REPO/notes.txt"
    git_commit "$CASE_REPO" "local commit" notes.txt
    advance_origin "other side"
    local head
    head=$(git -C "$CASE_REPO" rev-parse HEAD)
    run_capture invoke "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "diverged exit"
    assert_contains "$CAP_ERR" "diverged" "diverged message"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$head" "diverged HEAD unchanged"
    [ ! -e "$CASE_REPO/.git/MERGE_HEAD" ]
    assert_eq "$(log_count)" "0" "diverged does not install"
    git -C "$CASE_REPO" remote set-url origin "$CASE_DIR/missing.git"
    run_capture invoke "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "fetch failure exit"
    assert_contains "$CAP_ERR" "fetch" "fetch failure message"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$head" "fetch failure keeps HEAD"
    assert_eq "$(log_count)" "0" "fetch failure does not install"
    settings_unchanged
}

test_backup_rollback_and_symlink_refusal() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local first
    first=$(git -C "$CASE_REPO" rev-parse HEAD)
    printf 'second\n' >> "$CASE_REPO/notes.txt"
    git_commit "$CASE_REPO" "second" notes.txt
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local second
    second=$(git -C "$CASE_REPO" rev-parse HEAD)
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$second" "second binary"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint.prev")" "$first" "backup is first"
    run_capture invoke "$CASE_REPO/update.sh" --rollback --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "rollback exit"
    assert_contains "$CAP_OUT" "status: rolled-back" "rollback status"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$first" "binary restored"
    [ -f "$CASE_PREFIX/lib/vpaint/vpaint" ] && [ ! -L "$CASE_PREFIX/lib/vpaint/vpaint" ]
    assert_eq "$(marker_field commit)" "$first" "marker restored"
    settings_unchanged
    printf 'second-again\n' >> "$CASE_REPO/notes.txt"
    git_commit "$CASE_REPO" "second again" notes.txt
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local canary="$CASE_DIR/canary"
    printf 'canary\n' > "$canary"
    rm -f -- "$CASE_PREFIX/lib/vpaint/vpaint.prev"
    ln -s -- "$canary" "$CASE_PREFIX/lib/vpaint/vpaint.prev"
    local current
    current=$(cat "$CASE_PREFIX/lib/vpaint/vpaint")
    run_capture invoke "$CASE_REPO/update.sh" --rollback --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "symlink backup refused"
    assert_contains "$CAP_ERR" "symlink" "symlink message"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$current" "binary not replaced"
    assert_eq "$(cat "$canary")" "canary" "symlink target untouched"
    [ -L "$CASE_PREFIX/lib/vpaint/vpaint.prev" ]
    rm -f -- "$CASE_PREFIX/lib/vpaint/vpaint.prev"
    printf '%s\n' "$first" > "$CASE_PREFIX/lib/vpaint/vpaint.prev"
    chmod 0755 -- "$CASE_PREFIX/lib/vpaint/vpaint.prev"
    rm -f -- "$CASE_PREFIX/lib/vpaint/vpaint"
    ln -s -- "$canary" "$CASE_PREFIX/lib/vpaint/vpaint"
    run_capture invoke "$CASE_REPO/update.sh" --rollback --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "symlink destination refused"
    assert_eq "$(cat "$canary")" "canary" "destination symlink not followed"
    [ -L "$CASE_PREFIX/lib/vpaint/vpaint" ]
    settings_unchanged
}

test_master_fetch_recreates_missing_tracking_ref() {
    new_case
    add_origin
    git -C "$CASE_REPO" branch --unset-upstream
    advance_origin "tracking ref missing"
    local new
    new=$(git -C "$CASE_DIR/advance" rev-parse HEAD)
    git -C "$CASE_REPO" update-ref -d refs/remotes/origin/master
    if git -C "$CASE_REPO" rev-parse --verify --quiet refs/remotes/origin/master >/dev/null; then
        printf '  tracking ref was not removed\n' >&2
        return 1
    fi
    run_capture invoke "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "missing tracking ref update exit"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$new" "fetch recreates tracking ref"
    settings_unchanged
}

test_rollback_rejects_tampered_backup() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    printf 'second\n' >> "$CASE_REPO/notes.txt"
    git_commit "$CASE_REPO" "second" notes.txt
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local second marker_before
    second=$(cat "$CASE_PREFIX/lib/vpaint/vpaint")
    marker_before=$(cat "$CASE_PREFIX/lib/vpaint/installed.marker")
    printf 'tampered\n' >> "$CASE_PREFIX/lib/vpaint/vpaint.prev"
    run_capture invoke "$CASE_REPO/update.sh" --rollback --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "tampered rollback exit"
    assert_contains "$CAP_ERR" "checksum" "tampered backup checksum message"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$second" "binary not restored from tampered backup"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/installed.marker")" "$marker_before" "marker unchanged on refused rollback"
    settings_unchanged
}

test_install_failure_restores_backup() {
    new_case
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local first
    first=$(cat "$CASE_PREFIX/lib/vpaint/vpaint")
    write_failing_installer "$CASE_REPO/install.sh"
    git_commit "$CASE_REPO" "failing installer" install.sh
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "failed install exit"
    assert_contains "$CAP_ERR" "restore" "restore mentioned"
    assert_eq "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "$first" "previous binary restored"
    [ ! -L "$CASE_PREFIX/lib/vpaint/vpaint" ]
    assert_eq "$(marker_field commit)" "$(git -C "$CASE_REPO" rev-parse HEAD^)" "marker not advanced"
    assert_not_contains "$(cat "$CASE_PREFIX/lib/vpaint/vpaint")" "broken" "broken binary not kept"
    settings_unchanged
}

test_symlink_blocks_update_before_install() {
    new_case
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local calls
    calls=$(log_count)
    local canary="$CASE_DIR/marker-canary"
    printf 'marker-canary\n' > "$canary"
    rm -f -- "$CASE_PREFIX/lib/vpaint/installed.marker"
    ln -s -- "$canary" "$CASE_PREFIX/lib/vpaint/installed.marker"
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --force --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "marker symlink exit"
    assert_contains "$CAP_ERR" "symlink" "marker symlink message"
    assert_eq "$(log_count)" "$calls" "installer not called"
    assert_eq "$(cat "$canary")" "marker-canary" "marker symlink not followed"
    settings_unchanged
}

test_symlink_prefix_refused_cli_and_env() {
    new_case
    ln -s -- "$CASE_PREFIX" "$CASE_DIR/prefix-link"
    run_capture invoke "$CASE_REPO/update.sh" --check --no-pull --prefix "$CASE_DIR/prefix-link"
    assert_eq "$CAP_STATUS" "2" "symlink prefix CLI exit"
    assert_contains "$CAP_ERR" "symlink" "symlink prefix CLI message"
    run_capture invoke env PREFIX="$CASE_DIR/prefix-link" "$CASE_REPO/update.sh" --no-pull
    assert_eq "$CAP_STATUS" "2" "symlink prefix env exit"
    assert_contains "$CAP_ERR" "symlink" "symlink prefix env message"
    assert_eq "$(log_count)" "0" "symlink prefix must not install"
    settings_unchanged
}

test_settings_prefix_and_binary_mismatch() {
    new_case
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_HOME/.config/vpaint"
    assert_eq "$CAP_STATUS" "1" "settings prefix refused"
    settings_unchanged
    [ ! -e "$CASE_HOME/.config/vpaint/lib/vpaint/vpaint" ]
    printf 'tampered\n' > "$CASE_PREFIX/lib/vpaint/vpaint"
    chmod 0755 -- "$CASE_PREFIX/lib/vpaint/vpaint"
    local calls
    calls=$(log_count)
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "mismatch reinstall exit"
    assert_contains "$CAP_OUT" "status: updated" "mismatch updated"
    assert_eq "$(log_count)" "$((calls + 1))" "mismatch calls installer"
    settings_unchanged
}

test_rollback_without_backup_and_lock() {
    new_case
    run_capture invoke "$CASE_REPO/update.sh" --rollback --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "missing backup exit"
    assert_contains "$CAP_ERR" "backup" "missing backup message"
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    mkdir -p -- "$CASE_PREFIX/lib/vpaint/.update.lockdir"
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --force --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "lock exit"
    assert_contains "$CAP_ERR" "Another update" "lock message"
    [ -d "$CASE_PREFIX/lib/vpaint/.update.lockdir" ]
    settings_unchanged
}

test_run_after_update() {
    new_case
    CASE_RUN_LOG="$CASE_DIR/run.log"
    write_launch_installer "$CASE_REPO/install.sh"
    git_commit "$CASE_REPO" "launch installer" install.sh
    : > "$CASE_RUN_LOG"
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --run --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "run exit"
    assert_contains "$CAP_OUT" "status: updated" "run updated"
    assert_eq "$(cat "$CASE_RUN_LOG")" "launched" "binary launched"
    [ ! -d "$CASE_PREFIX/lib/vpaint/.update.lockdir" ]
    settings_unchanged
}

test_reexec_after_fast_forward_runs_new_updater() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local work="$CASE_DIR/advance-reexec"
    rm -rf -- "$work"
    git clone "$CASE_DIR/origin.git" "$work" >/dev/null
    git -C "$work" config protocol.file.allow always
    python3 - "$work/update.sh" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
needle = "#!/usr/bin/env bash\n"
insert = needle + "printf 'RAN_NEW_UPDATE_LOGIC\\n' >> \"${VPAINT_REEXEC_LOG:?}\"\n"
if not text.startswith(needle):
    raise SystemExit("shebang missing")
path.write_text(insert + text[len(needle):])
PY
    printf 'reexec\n' >> "$work/notes.txt"
    git_commit "$work" "updater reexec" update.sh notes.txt
    git -C "$work" push origin HEAD:master >/dev/null
    local new
    new=$(git -C "$work" rev-parse HEAD)
    local reexec_log="$CASE_DIR/reexec.log"
    : > "$reexec_log"
    local calls
    calls=$(log_count)
    run_capture invoke env VPAINT_REEXEC_LOG="$reexec_log" \
        "$CASE_REPO/update.sh" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "reexec update exit"
    assert_contains "$CAP_OUT" "status: updated" "reexec updated"
    assert_contains "$CAP_OUT" "Restarting with the checkout updater" "reexec announced"
    assert_eq "$(cat "$reexec_log")" "RAN_NEW_UPDATE_LOGIC" "new updater body ran once"
    assert_eq "$(git -C "$CASE_REPO" rev-parse HEAD)" "$new" "fast-forwarded before reexec"
    assert_eq "$(marker_field commit)" "$new" "marker written by the new updater"
    assert_eq "$(log_count)" "$((calls + 1))" "installer ran from the restarted updater"
    settings_unchanged
}

test_installed_copy_reexecs_checkout_updater() {
    new_case
    add_origin
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local installed="$CASE_DIR/installed-update.sh"
    cp -- "$CASE_REPO/update.sh" "$installed"
    chmod 755 -- "$installed"
    local work="$CASE_DIR/advance-installed"
    rm -rf -- "$work"
    git clone "$CASE_DIR/origin.git" "$work" >/dev/null
    git -C "$work" config protocol.file.allow always
    python3 - "$work/update.sh" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
needle = "#!/usr/bin/env bash\n"
insert = needle + "printf 'RAN_INSTALLED_REEXEC\\n' >> \"${VPAINT_REEXEC_LOG:?}\"\n"
if not text.startswith(needle):
    raise SystemExit("shebang missing")
path.write_text(insert + text[len(needle):])
PY
    printf 'installed-reexec\n' >> "$work/notes.txt"
    git_commit "$work" "installed helper reexec" update.sh notes.txt
    git -C "$work" push origin HEAD:master >/dev/null
    local reexec_log="$CASE_DIR/installed-reexec.log"
    : > "$reexec_log"
    run_capture invoke env \
        VPAINT_UPDATE_SOURCE="$CASE_REPO" \
        VPAINT_REEXEC_LOG="$reexec_log" \
        "$installed" --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "installed helper reexec exit"
    assert_eq "$(cat "$reexec_log")" "RAN_INSTALLED_REEXEC" "stale installed helper restarted"
    assert_contains "$CAP_OUT" "status: updated" "installed helper update status"
    settings_unchanged
}

test_reexec_guard_stops_a_loop() {
    new_case
    local running="$CASE_DIR/running-update.sh"
    cp -- "$CASE_REPO/update.sh" "$running"
    chmod 755 -- "$running"
    printf '\n# differ\n' >> "$CASE_REPO/update.sh"
    git_commit "$CASE_REPO" "differ updater" update.sh
    run_capture invoke env \
        VPAINT_UPDATE_SOURCE="$CASE_REPO" \
        VPAINT_UPDATE_REEXEC_COUNT=2 \
        "$running" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "reexec guard exit"
    assert_contains "$CAP_ERR" "stale updater" "reexec guard message"
    assert_eq "$(log_count)" "0" "guard does not install"
    settings_unchanged
}

test_no_pull_without_tracking_ref_installs() {
    new_case
    add_origin
    git -C "$CASE_REPO" branch --unset-upstream
    git -C "$CASE_REPO" update-ref -d refs/remotes/origin/master
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "no-pull without tracking ref exit"
    assert_contains "$CAP_OUT" "status: updated" "no-pull without tracking ref installs"
    assert_contains "$CAP_OUT" "not available locally" "missing upstream explained"
    assert_eq "$(log_count)" "1" "installer called without a tracking ref"
    settings_unchanged
}

test_missing_plugin_is_not_up_to_date() {
    new_case
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    rm -f -- "$CASE_PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
    local calls
    calls=$(log_count)
    run_capture invoke "$CASE_REPO/update.sh" --check --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "missing plugin check exit"
    assert_contains "$CAP_OUT" "status: update-available" "missing plugin is an update"
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "missing plugin reinstall exit"
    assert_contains "$CAP_OUT" "status: updated" "missing plugin reinstalled"
    assert_eq "$(log_count)" "$((calls + 1))" "missing plugin calls installer"
    [ -x "$CASE_PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so" ]
    settings_unchanged
}

test_share_symlink_refused_before_install() {
    new_case
    invoke "$CASE_REPO/update.sh" --no-pull --prefix "$CASE_PREFIX" >/dev/null
    local outside="$CASE_DIR/outside"
    mkdir -p -- "$outside"
    printf 'canary\n' > "$outside/canary.txt"
    rm -rf -- "$CASE_PREFIX/share"
    ln -s -- "$outside" "$CASE_PREFIX/share"
    local calls
    calls=$(log_count)
    run_capture invoke "$CASE_REPO/update.sh" --no-pull --force --prefix "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "share symlink exit"
    assert_contains "$CAP_ERR" "symlink" "share symlink message"
    assert_eq "$(log_count)" "$calls" "share symlink does not call installer"
    assert_eq "$(cat "$outside/canary.txt")" "canary" "outside tree untouched"
    [ ! -e "$outside/applications/vpaint.desktop" ]
    settings_unchanged
}

test_real_user_files_untouched() {
    if [ -n "$REAL_SETTINGS_STAMP" ]; then
        local now
        now=$(stat -c '%F %Y %s' -- "$REAL_SETTINGS")
        assert_eq "$now" "$REAL_SETTINGS_STAMP" "real settings.json unchanged"
    fi
    if [ -n "$REAL_BINARY_STAMP" ]; then
        local now_bin
        now_bin=$(stat -c '%F %Y %s' -- "$REAL_BINARY")
        assert_eq "$now_bin" "$REAL_BINARY_STAMP" "real installed binary unchanged"
    fi
    return 0
}

set -e
run_test static_contract test_static_contract
run_test help_and_usage test_help_and_usage
run_test non_git_refusal test_non_git_refusal
run_test dirty_tree_refusal test_dirty_tree_refusal
run_test install_up_to_date_force_and_check test_install_up_to_date_force_and_check
run_test check_reports_upstream_without_building test_check_reports_upstream_without_building
run_test local_commits_are_update_available test_local_commits_are_update_available
run_test installed_update_helper_uses_source_override test_installed_update_helper_uses_source_override
run_test fast_forward_update test_fast_forward_update
run_test master_fallback_and_missing_upstream test_master_fallback_and_missing_upstream
run_test diverged_and_fetch_failure test_diverged_and_fetch_failure
run_test master_fetch_recreates_missing_tracking_ref test_master_fetch_recreates_missing_tracking_ref
run_test backup_rollback_and_symlink_refusal test_backup_rollback_and_symlink_refusal
run_test rollback_rejects_tampered_backup test_rollback_rejects_tampered_backup
run_test install_failure_restores_backup test_install_failure_restores_backup
run_test symlink_blocks_update_before_install test_symlink_blocks_update_before_install
run_test symlink_prefix_refused_cli_and_env test_symlink_prefix_refused_cli_and_env
run_test settings_prefix_and_binary_mismatch test_settings_prefix_and_binary_mismatch
run_test rollback_without_backup_and_lock test_rollback_without_backup_and_lock
run_test run_after_update test_run_after_update
run_test reexec_after_fast_forward_runs_new_updater test_reexec_after_fast_forward_runs_new_updater
run_test installed_copy_reexecs_checkout_updater test_installed_copy_reexecs_checkout_updater
run_test reexec_guard_stops_a_loop test_reexec_guard_stops_a_loop
run_test no_pull_without_tracking_ref_installs test_no_pull_without_tracking_ref_installs
run_test missing_plugin_is_not_up_to_date test_missing_plugin_is_not_up_to_date
run_test share_symlink_refused_before_install test_share_symlink_refused_before_install
run_test real_user_files_untouched test_real_user_files_untouched

if [ "$FAILURES" -ne 0 ]; then
    printf '%s test(s) failed\n' "$FAILURES" >&2
    exit 1
fi
printf 'all update.sh tests passed\n'
