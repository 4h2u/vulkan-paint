#!/usr/bin/env bash
# Exercise install-local.sh / uninstall-local.sh / install.sh prefix guards
# without a Cargo build and without touching the user's real prefix.
set -u

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SOURCE_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
FAILURES=0
TMP_ROOT=""

TMP_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-install-test.XXXXXX")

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

pass() { printf 'PASS %s\n' "$1"; }
fail_test() {
    printf 'FAIL %s\n' "$1" >&2
    if [ -n "${2:-}" ]; then
        printf '%s\n' "$2" >&2
    fi
    FAILURES=$((FAILURES + 1))
}

run_test() {
    local name=$1 status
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
    local got=$1 expected=$2 message=$3
    if [ "$got" != "$expected" ]; then
        printf '  %s\n  got: [%s]\n  expected: [%s]\n' "$message" "$got" "$expected" >&2
        return 1
    fi
}

assert_contains() {
    local haystack=$1 needle=$2 message=$3
    case "$haystack" in
        *"$needle"*) return 0 ;;
    esac
    printf '  %s\n  missing: [%s]\n  in: [%s]\n' "$message" "$needle" "$haystack" >&2
    return 1
}

assert_not_contains() {
    local haystack=$1 needle=$2 message=$3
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

make_stubs() {
    STUB_DIR=$1
    mkdir -p -- "$STUB_DIR"
    cat > "$STUB_DIR/cargo" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> "${VPAINT_CARGO_LOG:?}"
exit 0
EOF
    cat > "$STUB_DIR/xdg-mime" <<'EOF'
#!/bin/sh
printf 'xdg-mime %s\n' "$*" >> "${VPAINT_SIDE_LOG:?}"
exit 0
EOF
    cat > "$STUB_DIR/kbuildsycoca6" <<'EOF'
#!/bin/sh
printf 'kbuildsycoca6 %s\n' "$*" >> "${VPAINT_SIDE_LOG:?}"
exit 0
EOF
    for tool in update-desktop-database update-mime-database gtk-update-icon-cache; do
        cat > "$STUB_DIR/$tool" <<EOF
#!/bin/sh
printf '$tool %s\n' "\$*" >> "\${VPAINT_SIDE_LOG:?}"
exit 0
EOF
        chmod 755 -- "$STUB_DIR/$tool"
    done
    chmod 755 -- "$STUB_DIR/cargo" "$STUB_DIR/xdg-mime" "$STUB_DIR/kbuildsycoca6"
}

new_fixture() {
    CASE_DIR=$(mktemp -d "$TMP_ROOT/case.XXXXXX")
    CASE_REPO="$CASE_DIR/repo"
    CASE_HOME="$CASE_DIR/home"
    CASE_PREFIX="$CASE_DIR/prefix"
    CASE_SIDE="$CASE_DIR/side.log"
    CASE_CARGO="$CASE_DIR/cargo.log"
    mkdir -p -- \
        "$CASE_REPO/scripts" \
        "$CASE_REPO/assets" \
        "$CASE_REPO/packaging" \
        "$CASE_REPO/crates" \
        "$CASE_REPO/plugins/vpaint-plugin-ascii-wake" \
        "$CASE_REPO/target/release" \
        "$CASE_HOME/.config/vpaint"
    printf 'settings-canary\n' > "$CASE_HOME/.config/vpaint/settings.json"
    CASE_SETTINGS_SUM=$(sha256sum -- "$CASE_HOME/.config/vpaint/settings.json" | awk '{ print $1; exit }')
    cp -- "$SOURCE_ROOT/scripts/install-local.sh" "$CASE_REPO/scripts/install-local.sh"
    cp -- "$SOURCE_ROOT/scripts/uninstall-local.sh" "$CASE_REPO/scripts/uninstall-local.sh"
    chmod 755 -- "$CASE_REPO/scripts/install-local.sh" "$CASE_REPO/scripts/uninstall-local.sh"
    printf '<svg xmlns="http://www.w3.org/2000/svg"/>\n' > "$CASE_REPO/assets/vpaint.svg"
    printf 'png\n' > "$CASE_REPO/assets/vpaint.png"
    printf '[Desktop Entry]\nType=Application\nExec=vpaint %%F\n' > "$CASE_REPO/packaging/vpaint.desktop"
    printf '[Desktop Entry]\nType=Service\n' > "$CASE_REPO/packaging/vpaint-context.desktop"
    printf '<mime-info/>\n' > "$CASE_REPO/packaging/vpaint-mime.xml"
    printf '[Thumbnailer Entry]\nExec=vpaint\n' > "$CASE_REPO/packaging/vpaint.thumbnailer"
    printf 'version = "0.1.0"\n' > "$CASE_REPO/Cargo.toml"
    printf 'lock\n' > "$CASE_REPO/Cargo.lock"
    printf 'channel = "1.98.1"\n' > "$CASE_REPO/rust-toolchain.toml"
    printf 'src\n' > "$CASE_REPO/crates/a.rs"
    printf 'plugin-src\n' > "$CASE_REPO/plugins/vpaint-plugin-ascii-wake/lib.rs"
    printf '#!/bin/sh\necho fake\n' > "$CASE_REPO/target/release/vpaint"
    printf 'plugin\n' > "$CASE_REPO/target/release/libvpaint_plugin_ascii_wake.so"
    chmod 755 -- "$CASE_REPO/target/release/vpaint" \
        "$CASE_REPO/target/release/libvpaint_plugin_ascii_wake.so"
    touch -d '2020-01-01 00:00:00' \
        "$CASE_REPO/crates/a.rs" \
        "$CASE_REPO/plugins/vpaint-plugin-ascii-wake/lib.rs" \
        "$CASE_REPO/assets/vpaint.svg" \
        "$CASE_REPO/assets/vpaint.png" \
        "$CASE_REPO/packaging/vpaint.desktop" \
        "$CASE_REPO/packaging/vpaint-context.desktop" \
        "$CASE_REPO/packaging/vpaint-mime.xml" \
        "$CASE_REPO/packaging/vpaint.thumbnailer" \
        "$CASE_REPO/Cargo.toml" \
        "$CASE_REPO/Cargo.lock" \
        "$CASE_REPO/rust-toolchain.toml"
    # Directory mtimes change when children are touched. Pin those too, or
    # find -newer treats the directory itself as a reason to rebuild.
    touch -d '2020-01-01 00:00:00' \
        "$CASE_REPO/crates" \
        "$CASE_REPO/plugins" \
        "$CASE_REPO/plugins/vpaint-plugin-ascii-wake" \
        "$CASE_REPO/assets" \
        "$CASE_REPO/packaging"
    touch -d '2021-01-01 00:00:00' \
        "$CASE_REPO/target/release/vpaint" \
        "$CASE_REPO/target/release/libvpaint_plugin_ascii_wake.so"
    make_stubs "$CASE_DIR/stubs"
    : > "$CASE_SIDE"
    : > "$CASE_CARGO"
}

invoke_install() {
    env -i \
        HOME="$CASE_HOME" \
        PATH="$CASE_DIR/stubs:/usr/bin:/bin" \
        PREFIX="${1:-$CASE_PREFIX}" \
        VPAINT_SIDE_LOG="$CASE_SIDE" \
        VPAINT_CARGO_LOG="$CASE_CARGO" \
        bash "$CASE_REPO/scripts/install-local.sh"
}

settings_unchanged() {
    local sum
    sum=$(sha256sum -- "$CASE_HOME/.config/vpaint/settings.json" | awk '{ print $1; exit }')
    [ "$sum" = "$CASE_SETTINGS_SUM" ]
}

test_contained_install_and_no_session_tools() {
    new_fixture
    run_capture invoke_install "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "contained install exit"
    assert_contains "$CAP_OUT" "Vulkan Paint installed at: $CASE_PREFIX" "success names prefix"
    [ -x "$CASE_PREFIX/lib/vpaint/vpaint" ]
    [ ! -L "$CASE_PREFIX/lib/vpaint/vpaint" ]
    [ -x "$CASE_PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so" ]
    [ -f "$CASE_PREFIX/share/applications/vpaint.desktop" ]
    assert_not_contains "$CASE_SIDE" "xdg-mime" "custom prefix must not set a MIME default"
    assert_not_contains "$CASE_SIDE" "kbuildsycoca6" "custom prefix must not rebuild KSyCoCa"
    assert_eq "$(cat "$CASE_CARGO")" "" "fresh artifacts must not rebuild"
    settings_unchanged
}

test_share_symlink_does_not_escape() {
    new_fixture
    local outside="$CASE_DIR/outside"
    mkdir -p -- "$outside"
    printf 'canary\n' > "$outside/canary.txt"
    mkdir -p -- "$CASE_PREFIX"
    ln -s -- "$outside" "$CASE_PREFIX/share"
    run_capture invoke_install "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "1" "share symlink exit"
    assert_contains "$CAP_ERR" "symlink" "share symlink message"
    assert_not_contains "$CAP_OUT" "Vulkan Paint installed" "no success after escape"
    assert_eq "$(cat "$outside/canary.txt")" "canary" "outside canary intact"
    [ ! -e "$outside/applications/vpaint.desktop" ]
    [ ! -e "$outside/vpaint/plugins/libvpaint_plugin_ascii_wake.so" ]
    settings_unchanged
}

test_uninstall_refuses_share_symlink() {
    new_fixture
    local outside="$CASE_DIR/outside"
    mkdir -p -- "$outside/applications"
    printf 'outside-desktop\n' > "$outside/applications/vpaint.desktop"
    printf 'foreign\n' > "$outside/applications/foreign.desktop"
    mkdir -p -- "$CASE_PREFIX/bin"
    printf 'bin\n' > "$CASE_PREFIX/bin/vpaint"
    ln -s -- "$outside" "$CASE_PREFIX/share"
    run_capture env -i HOME="$CASE_HOME" PATH="/usr/bin:/bin" PREFIX="$CASE_PREFIX" \
        bash "$SOURCE_ROOT/scripts/uninstall-local.sh"
    assert_eq "$CAP_STATUS" "1" "uninstall symlink exit"
    assert_contains "$CAP_ERR" "symlink" "uninstall symlink message"
    assert_eq "$(cat "$outside/applications/vpaint.desktop")" "outside-desktop" "outside desktop kept"
    assert_eq "$(cat "$outside/applications/foreign.desktop")" "foreign" "foreign file kept"
    [ -f "$CASE_PREFIX/bin/vpaint" ]
    settings_unchanged
}

test_user_prefix_may_refresh_session_tools() {
    new_fixture
    local user_prefix="$CASE_HOME/.local"
    run_capture invoke_install "$user_prefix"
    assert_eq "$CAP_STATUS" "0" "user prefix install exit"
    assert_contains "$(cat "$CASE_SIDE")" "xdg-mime default vpaint.desktop application/x-vpaint" \
        "user prefix sets the vpaint MIME default"
    assert_contains "$(cat "$CASE_SIDE")" "kbuildsycoca6" "user prefix refreshes KSyCoCa"
    settings_unchanged
}

test_stale_plugin_artifact_rebuilds() {
    new_fixture
    # Binary is newer than every source, so the app-binary mtime check would
    # skip the build. Only the plugin artifact is older than its sources.
    touch -d '2021-06-01 00:00:00' "$CASE_REPO/plugins/vpaint-plugin-ascii-wake/lib.rs"
    touch -d '2021-06-01 00:00:00' \
        "$CASE_REPO/plugins" \
        "$CASE_REPO/plugins/vpaint-plugin-ascii-wake"
    touch -d '2020-01-01 00:00:00' "$CASE_REPO/target/release/libvpaint_plugin_ascii_wake.so"
    touch -d '2023-01-01 00:00:00' "$CASE_REPO/target/release/vpaint"
    run_capture invoke_install "$CASE_PREFIX"
    assert_eq "$CAP_STATUS" "0" "stale plugin install exit"
    assert_contains "$(cat "$CASE_CARGO")" "vpaint-plugin-ascii-wake" "stale plugin rebuilds"
    settings_unchanged
}

test_install_sh_refuses_symlink_prefix_and_share() {
    local link="$TMP_ROOT/prefix-link"
    local prefix="$TMP_ROOT/real-prefix"
    local outside="$TMP_ROOT/share-outside"
    mkdir -p -- "$prefix" "$outside"
    ln -s -- "$prefix" "$link"
    run_capture env PREFIX="$link" "$SOURCE_ROOT/install.sh" --no-build
    assert_eq "$CAP_STATUS" "1" "install.sh symlink prefix exit"
    assert_contains "$CAP_ERR" "symlink" "install.sh symlink prefix message"
    assert_not_contains "$CAP_OUT" "Fetching" "symlink prefix must not fetch"
    assert_not_contains "$CAP_ERR" "rustup" "symlink prefix must not fetch rustup"
    rm -f -- "$link"
    ln -s -- "$outside" "$prefix/share"
    run_capture env PREFIX="$prefix" "$SOURCE_ROOT/install.sh" --no-build
    assert_eq "$CAP_STATUS" "1" "install.sh share symlink exit"
    assert_contains "$CAP_ERR" "symlinked path component" "install.sh share symlink message"
    assert_not_contains "$CAP_ERR" "rustup" "share symlink must not reach rustup"
    [ ! -e "$outside/applications/vpaint.desktop" ]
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
}

set -e
run_test contained_install_and_no_session_tools test_contained_install_and_no_session_tools
run_test share_symlink_does_not_escape test_share_symlink_does_not_escape
run_test uninstall_refuses_share_symlink test_uninstall_refuses_share_symlink
run_test user_prefix_may_refresh_session_tools test_user_prefix_may_refresh_session_tools
run_test stale_plugin_artifact_rebuilds test_stale_plugin_artifact_rebuilds
run_test install_sh_refuses_symlink_prefix_and_share test_install_sh_refuses_symlink_prefix_and_share
run_test real_user_files_untouched test_real_user_files_untouched

if [ "$FAILURES" -ne 0 ]; then
    printf '%s test(s) failed\n' "$FAILURES" >&2
    exit 1
fi
printf 'all install-local tests passed\n'
