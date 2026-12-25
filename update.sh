#!/usr/bin/env bash
# Update a user-local Vulkan Paint install from this git source checkout.
#
#   ./update.sh                  # fetch, fast-forward, build, install
#   ./update.sh --check          # report installed vs source/upstream; no build
#   ./update.sh --no-pull        # install the current checkout without fetching
#   ./update.sh --rollback       # restore the previous regular-file binary
#   PREFIX=/tmp/vpaint ./update.sh
#
# Git-source only. This project publishes no release tags and no GitHub
# release assets, so this script does not download a packaged release.
# It never uses sudo, never resets or stashes, and never discards local changes.
set -euo pipefail
umask 022
export LC_ALL=C

APP_ID=vpaint
BIN_NAME=vpaint
MARKER_NAME=installed.marker
BACKUP_NAME=vpaint.prev
MARKER_BACKUP_NAME=installed.marker.prev
LOCK_NAME=.update.lockdir
MARKER_FORMAT=1

CLEANUP_FILES=()
CLEANUP_DIRS=()
LOCK_HELD=0
LOCK_DIR=""
BACKED_UP_BIN=0
BACKED_UP_MARKER=0
RESTORE_ON_FAIL=0

usage() {
    cat <<USAGE
Usage: $0 [--check] [--no-pull] [--force] [--rollback] [--run] [--prefix DIR]

Update a user-local Vulkan Paint install from this git source checkout.

This is a git-source updater only. It does not download GitHub release
assets, because none are published and there are no release tags. It will
not run as root, will not use sudo, and will not reset, stash, rebase, or
force-pull. A dirty work tree (any non-ignored change, including untracked
files) stops an install so local work is not discarded or baked into a
binary that the commit marker would misrepresent.

Default:
  Require git and a checkout whose root is this script. Fetch origin and
  fast-forward only the current branch to its upstream. If master has no
  upstream, origin/master is used when that remote ref exists. The updater
  does not set upstream and does not run git hooks. It then runs ./install.sh
  (locked Cargo fetch/build, no sudo) into PREFIX (default: \$HOME/.local).
  Settings in ~/.config/vpaint/settings.json are not read or written. The
  previous regular-file binary is copied to \$PREFIX/lib/vpaint/vpaint.prev.
  \$PREFIX/lib/vpaint/installed.marker records the version, commit, and
  binary sha256 so --check can compare the install with source and upstream.

Options:
  --check       Fetch origin (unless --no-pull) and report installed,
                source, and upstream version/commit. No build, no install,
                no backup, and no fast-forward. Exit 0 when the report
                succeeds, including when an update is available or the
                install is missing. Read the status: line.
  --no-pull     Do not fetch or fast-forward. With the default action, build
                and install the current checkout. With --check, compare
                against local refs only.
  --force       Rebuild and reinstall even if the marker already matches
                the current commit and binary sha256.
  --rollback    Restore the previous regular-file binary and marker backup.
                Does not fetch, build, or modify the git work tree. A
                symlink at the backup or destination is refused, not followed.
  --run         After a successful update, an already up-to-date result, or
                a rollback, start the regular file at \$PREFIX/lib/vpaint/vpaint.
                Not accepted with --check.
  --prefix DIR  Installation prefix. Overrides PREFIX. A leading ~/ is
                expanded. Empty, missing, and the root directory are rejected.
  -h, --help    Show this help.

Environment:
  PREFIX        Installation prefix when --prefix is omitted
                (default: \$HOME/.local). An empty PREFIX uses that default.
  VPAINT_UPDATE_SOURCE
                Checkout to update when this is the installed copy of
                update.sh (the startup check sets it to the recorded path).

Status lines (stdout):
  up-to-date, update-available, not-installed, diverged, ahead,
  updated, rolled-back

Exit codes:
  0  success, already up to date, rollback restored, or check report completed
  1  operational error (not a git checkout, dirty tree, fetch or
     fast-forward failure, install failure, rollback failure, root)
  2  usage error (unknown argument, bad or empty prefix, conflicting options)

Quit Vulkan Paint before updating. A running process keeps the old binary
inode until it exits; this script does not kill it.
USAGE
}

fail() {
    echo "Error: $*" >&2
    if [ "$RESTORE_ON_FAIL" -eq 1 ]; then
        RESTORE_ON_FAIL=0
        echo "Error: restoring the previous binary because the install was not recorded." >&2
        restore_previous || true
    fi
    exit 1
}

release_lock() {
    if [ "$LOCK_HELD" -eq 1 ] && [ -n "$LOCK_DIR" ] && [ -d "$LOCK_DIR" ] && [ ! -L "$LOCK_DIR" ]; then
        rmdir -- "$LOCK_DIR" 2>/dev/null || true
    fi
    LOCK_HELD=0
}

usage_error() {
    echo "Error: $*" >&2
    usage >&2
    exit 2
}

cleanup() {
    local status=$?
    local path
    if [ "$LOCK_HELD" -eq 1 ] && [ -n "$LOCK_DIR" ] && [ -d "$LOCK_DIR" ] && [ ! -L "$LOCK_DIR" ]; then
        rmdir -- "$LOCK_DIR" 2>/dev/null || true
    fi
    if [ "${#CLEANUP_FILES[@]}" -gt 0 ]; then
        for path in "${CLEANUP_FILES[@]}"; do
            if [ -n "$path" ] && [ ! -L "$path" ]; then
                rm -f -- "$path" 2>/dev/null || true
            fi
        done
    fi
    if [ "${#CLEANUP_DIRS[@]}" -gt 0 ]; then
        for path in "${CLEANUP_DIRS[@]}"; do
            if [ -n "$path" ] && [ -d "$path" ] && [ ! -L "$path" ]; then
                rmdir -- "$path" 2>/dev/null || true
            fi
        done
    fi
    exit "$status"
}
trap cleanup EXIT

is_regular_file() {
    [ -f "$1" ] && [ ! -L "$1" ]
}

path_is_inside() {
    local child=$1
    local parent=$2
    local parent_len
    [ -n "$child" ] && [ -n "$parent" ] || return 1
    parent_len=${#parent}
    [ "${#child}" -ge "$parent_len" ] || return 1
    [ "${child:0:parent_len}" = "$parent" ] || return 1
    [ "$child" = "$parent" ] && return 0
    [ "${child:parent_len:1}" = "/" ]
}

settings_dir() {
    if [ -n "${XDG_CONFIG_HOME:-}" ]; then
        printf '%s\n' "${XDG_CONFIG_HOME%/}/vpaint"
    elif [ -n "${HOME:-}" ]; then
        printf '%s\n' "$HOME/.config/vpaint"
    fi
}

assert_not_settings_path() {
    local path=$1
    local settings
    case "$path" in
        ""|*$'\n'*|*$'\r'*) fail "Refusing unsafe path." ;;
        *settings.json*) fail "Refusing to touch a settings.json path." ;;
    esac
    settings=$(settings_dir || true)
    if [ -n "$settings" ] && path_is_inside "$path" "$settings"; then
        fail "Refusing to write inside the settings directory ($settings)."
    fi
}

require_tool() {
    command -v "$1" >/dev/null 2>&1 || fail "Required command not found: $1"
}

redact_file() {
    sed -E \
        -e 's#([a-zA-Z][a-zA-Z0-9+.-]*://)[^/@[:space:]]+@#\1[redacted]@#g' \
        -e 's#(ghp_|github_pat_|gho_|ghu_|ghs_|ghr_|glpat-)[A-Za-z0-9_]+#\1[redacted]#g' \
        -- "$1"
}

copy_regular_atomic() {
    local src=$1
    local dest=$2
    local mode=$3
    local dir tmp
    is_regular_file "$src" || fail "Refusing to copy a non-regular file: $src"
    assert_not_settings_path "$src"
    assert_not_settings_path "$dest"
    dir=$(dirname -- "$dest")
    [ -d "$dir" ] && [ ! -L "$dir" ] || fail "Destination directory is missing or is a symlink: $dir"
    if [ -L "$dest" ]; then
        fail "Refusing to follow or replace a symlink: $dest"
    fi
    if [ -e "$dest" ] && [ ! -f "$dest" ]; then
        fail "Destination exists and is not a regular file: $dest"
    fi
    tmp=$(mktemp "$dir/.vpaint-tmp.XXXXXX")
    CLEANUP_FILES+=("$tmp")
    # Content copy, not cp -a. Preserving owner/xattrs fails on 9p and other
    # filesystems that reject those attributes; the mode is set explicitly.
    cp -- "$src" "$tmp" || fail "Could not copy $src"
    is_regular_file "$tmp" || fail "Temporary copy is not a regular file."
    cmp -s -- "$src" "$tmp" || fail "Temporary copy does not match the source."
    chmod "$mode" -- "$tmp"
    if command -v sync >/dev/null 2>&1; then
        sync -- "$tmp" 2>/dev/null || true
    fi
    mv -T -- "$tmp" "$dest"
    is_regular_file "$dest" || fail "Replacement is not a regular file: $dest"
    cmp -s -- "$src" "$dest" || fail "Replacement verification failed: $dest"
}

hash_regular_file() {
    local file=$1
    local sum
    is_regular_file "$file" || return 1
    sum=$(sha256sum -- "$file" | awk '{ print $1; exit }')
    [[ "$sum" =~ ^[0-9a-f]{64}$ ]] || return 1
    printf '%s\n' "$sum"
}

read_source_version() {
    local file="$REPO_ROOT/Cargo.toml"
    local version
    [ -f "$file" ] && [ ! -L "$file" ] || fail "Cargo.toml is missing; cannot determine the version."
    version=$(awk -F'"' '/^version = / { print $2; exit }' "$file")
    [ -n "$version" ] || fail "Version could not be read from Cargo.toml."
    [[ "$version" =~ ^[0-9A-Za-z.+_-]+$ ]] || fail "Invalid version in Cargo.toml."
    SOURCE_VERSION=$version
}

load_marker() {
    local file=$1
    local line key value
    MARKER_VALID=0
    MARKER_VERSION_FIELD=""
    MARKER_APP_VERSION=""
    MARKER_COMMIT=""
    MARKER_SHA=""
    MARKER_BRANCH=""
    if [ ! -e "$file" ]; then
        return 0
    fi
    if [ -L "$file" ] || [ ! -f "$file" ]; then
        return 0
    fi
    while IFS= read -r line || [ -n "$line" ]; do
        [ "${#line}" -le 200 ] || continue
        case "$line" in
            ""|\#*) continue ;;
            *=*) ;;
            *) continue ;;
        esac
        key=${line%%=*}
        value=${line#*=}
        case "$key" in
            marker_version) MARKER_VERSION_FIELD=$value ;;
            version) MARKER_APP_VERSION=$value ;;
            commit) MARKER_COMMIT=$value ;;
            binary_sha256) MARKER_SHA=$value ;;
            branch) MARKER_BRANCH=$value ;;
        esac
    done < "$file"
    [ "$MARKER_VERSION_FIELD" = "$MARKER_FORMAT" ] || return 0
    [[ "$MARKER_COMMIT" =~ ^[0-9a-f]{40}$ ]] || return 0
    [[ "$MARKER_SHA" =~ ^[0-9a-f]{64}$ ]] || return 0
    [[ "$MARKER_APP_VERSION" =~ ^[0-9A-Za-z.+_-]+$ ]] || return 0
    MARKER_VALID=1
}

write_marker() {
    local dest="$PREFIX/lib/$APP_ID/$MARKER_NAME"
    local dir tmp commit sha branch now
    commit=$(git -C "$REPO_ROOT" rev-parse HEAD)
    [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || fail "HEAD is not a full commit id."
    sha=$(hash_regular_file "$PREFIX/lib/$APP_ID/$BIN_NAME") \
        || fail "Installed binary is not a regular file that can be hashed."
    branch=$BRANCH
    [[ "$branch" =~ ^[A-Za-z0-9._/-]+$ ]] || branch=unknown
    now=$(date -u +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || printf 'unknown')
    [[ "$now" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$ ]] || now=unknown
    assert_not_settings_path "$dest"
    if [ -L "$dest" ]; then
        fail "Refusing to write the install marker through a symlink: $dest"
    fi
    dir=$(dirname -- "$dest")
    [ -d "$dir" ] && [ ! -L "$dir" ] || fail "Install directory is missing or is a symlink."
    tmp=$(mktemp "$dir/.vpaint-marker.XXXXXX")
    CLEANUP_FILES+=("$tmp")
    cat > "$tmp" <<EOF
marker_version=$MARKER_FORMAT
version=$SOURCE_VERSION
commit=$commit
branch=$branch
binary_sha256=$sha
installed_at=$now
EOF
    chmod 0644 -- "$tmp" || fail "Could not set install marker permissions."
    mv -T -- "$tmp" "$dest" || fail "Could not record the install marker."
    is_regular_file "$dest" || fail "Install marker is not a regular file."
}

# Walk every component of path. A symlink anywhere under PREFIX is an escape:
# install(1) and rm follow a symlinked parent and would write or delete outside
# the prefix while the success text still names PREFIX.
refuse_symlink_components() {
    local path=$1
    local cursor part rest
    [ -n "$path" ] || fail "Refusing an empty path."
    if [ -L "$PREFIX" ]; then
        fail "Refusing symlinked installation prefix: $PREFIX"
    fi
    case "$path" in
        "$PREFIX"|"$PREFIX"/*) ;;
        *) fail "Refusing path outside prefix: $path" ;;
    esac
    if [ "$path" = "$PREFIX" ]; then
        return 0
    fi
    rest=${path#"$PREFIX"/}
    cursor=$PREFIX
    while [ -n "$rest" ]; do
        part=${rest%%/*}
        [ -n "$part" ] || fail "Refusing an empty path component in $path"
        cursor="$cursor/$part"
        if [ -L "$cursor" ]; then
            fail "Refusing symlinked path component: $cursor"
        fi
        case "$rest" in
            */*) rest=${rest#*/} ;;
            *) rest="" ;;
        esac
    done
}

refuse_install_tree() {
    local path
    for path in \
        "$PREFIX" \
        "$PREFIX/bin" \
        "$PREFIX/lib" \
        "$PREFIX/lib/$APP_ID" \
        "$PREFIX/lib/$APP_ID/$BIN_NAME" \
        "$PREFIX/lib/$APP_ID/$MARKER_NAME" \
        "$PREFIX/lib/$APP_ID/$BACKUP_NAME" \
        "$PREFIX/lib/$APP_ID/$MARKER_BACKUP_NAME" \
        "$PREFIX/lib/$APP_ID/update.sh" \
        "$PREFIX/lib/$APP_ID/source-checkout" \
        "$PREFIX/share" \
        "$PREFIX/share/applications" \
        "$PREFIX/share/applications/vpaint.desktop" \
        "$PREFIX/share/icons" \
        "$PREFIX/share/mime" \
        "$PREFIX/share/thumbnailers" \
        "$PREFIX/share/kio" \
        "$PREFIX/share/kio/servicemenus" \
        "$PREFIX/share/vpaint" \
        "$PREFIX/share/vpaint/plugins" \
        "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
    do
        refuse_symlink_components "$path"
    done
}

# Binary hash alone is not "installed". A deleted plugin, desktop file, or a
# stale updater helper must not be reported as up to date.
payload_is_complete() {
    local plugin="$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
    local desktop="$PREFIX/share/applications/vpaint.desktop"
    local helper="$PREFIX/lib/$APP_ID/update.sh"
    local source_file="$PREFIX/lib/$APP_ID/source-checkout"
    local recorded recorded_real repo_real helper_sha checkout_sha
    is_regular_file "$plugin" && [ -x "$plugin" ] || return 1
    is_regular_file "$desktop" || return 1
    is_regular_file "$helper" && [ -x "$helper" ] || return 1
    is_regular_file "$REPO_ROOT/update.sh" || return 1
    helper_sha=$(hash_regular_file "$helper") || return 1
    checkout_sha=$(hash_regular_file "$REPO_ROOT/update.sh") || return 1
    [ "$helper_sha" = "$checkout_sha" ] || return 1
    is_regular_file "$source_file" || return 1
    recorded=$(head -n 1 -- "$source_file" || true)
    [ -n "$recorded" ] || return 1
    recorded_real=$(realpath -e -- "$recorded" 2>/dev/null || true)
    repo_real=$(realpath -e -- "$REPO_ROOT") || return 1
    [ -n "$recorded_real" ] && [ "$recorded_real" = "$repo_real" ]
}

install_is_current() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local head sha
    load_marker "$PREFIX/lib/$APP_ID/$MARKER_NAME"
    [ "$MARKER_VALID" -eq 1 ] || return 1
    head=$(git -C "$REPO_ROOT" rev-parse HEAD)
    [ "$MARKER_COMMIT" = "$head" ] || return 1
    [ "$MARKER_APP_VERSION" = "$SOURCE_VERSION" ] || return 1
    is_regular_file "$bin" || return 1
    [ -x "$bin" ] || return 1
    sha=$(hash_regular_file "$bin") || return 1
    [ "$sha" = "$MARKER_SHA" ] || return 1
    payload_is_complete
}

# Hash the script that is already parsed, before fetch or fast-forward can
# replace it on disk. A later mismatch means this process is a stale body.
capture_running_updater() {
    local running
    running=$(realpath -e -- "$0") || fail "Cannot resolve the running updater."
    is_regular_file "$running" || fail "The running updater is not a regular file."
    RUNNING_UPDATE_PATH=$running
    RUNNING_UPDATE_SHA=$(hash_regular_file "$running") \
        || fail "Cannot hash the running updater."
}

# The shell does not re-read update.sh after git replaces it. Restart the
# checkout copy so a pulled bugfix actually runs before the marker advances.
# VPAINT_UPDATE_REEXEC_COUNT stops a pathological loop if the file keeps
# changing; two restarts cover "installed copy was old" plus "pull replaced it".
reexec_checkout_updater() {
    local mode=$1
    local count current now
    local -a args
    count=${VPAINT_UPDATE_REEXEC_COUNT:-0}
    current="$REPO_ROOT/update.sh"
    is_regular_file "$current" || fail "Checkout update.sh is missing or is not a regular file."
    [ -x "$current" ] || fail "Checkout update.sh is not executable."
    now=$(hash_regular_file "$current") || fail "Cannot hash checkout update.sh."
    [ "$now" = "$RUNNING_UPDATE_SHA" ] && return 0
    if [ "$count" -ge 2 ]; then
        fail "update.sh still differs after restarting the updater. Refusing to continue with a stale updater body."
    fi
    echo "[update] Restarting with the checkout updater so the current update.sh runs."
    export VPAINT_UPDATE_REEXEC_COUNT=$((count + 1))
    args=()
    if [ "$mode" = "no-pull" ] || [ "$NO_PULL" -eq 1 ]; then
        args+=(--no-pull)
    fi
    [ "$CHECK" -eq 1 ] && args+=(--check)
    [ "$FORCE" -eq 1 ] && args+=(--force)
    [ "$RUN" -eq 1 ] && args+=(--run)
    args+=(--prefix "$PREFIX")
    exec "$current" "${args[@]}"
}

worktree_change_count() {
    git -C "$REPO_ROOT" status --porcelain --untracked-files=normal | wc -l | awk '{ print $1; exit }'
}

require_clean_worktree() {
    local count
    count=$(worktree_change_count)
    if [ "$count" != "0" ]; then
        fail "Working tree has $count non-ignored local change(s). Refusing to update so those changes are not discarded, stashed, or recorded as a clean commit. Ignored files such as target/ are allowed. Commit or remove the changes and retry."
    fi
}

validate_ref_name() {
    case "$1" in
        ""|-*|*$'\n'*|*$'\r'*|*[[:space:]]*|*[\;\&\|\$\`\<\>\(\)]*|*'..'*)
            return 1
            ;;
    esac
    return 0
}

resolve_repo_root() {
    local script_path top inside bare
    require_tool realpath
    if [ -n "${VPAINT_UPDATE_SOURCE:-}" ]; then
        REPO_ROOT=$(realpath -e -- "$VPAINT_UPDATE_SOURCE") \
            || fail "Cannot resolve VPAINT_UPDATE_SOURCE."
        case "$REPO_ROOT" in
            ""|*$'\n'*|*$'\r'*) fail "VPAINT_UPDATE_SOURCE contains an unsafe path." ;;
        esac
    else
        script_path=$(realpath -e -- "$0") || fail "Cannot resolve the path of update.sh."
        case "$script_path" in
            *$'\n'*|*$'\r'*) fail "update.sh path contains a newline." ;;
        esac
        REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$script_path")" && pwd)
    fi
    if [ ! -e "$REPO_ROOT/.git" ]; then
        fail "This directory is not a git checkout. Vulkan Paint's updater only updates a git source tree. It does not download GitHub release assets, because none are published. Clone the repository and run ./update.sh there, or reinstall the current sources with ./install.sh."
    fi
    require_tool git
    inside=$(git -C "$REPO_ROOT" rev-parse --is-inside-work-tree 2>/dev/null || true)
    [ "$inside" = "true" ] || fail "This directory is not a git work tree. The updater only supports a git source checkout and does not download release assets."
    bare=$(git -C "$REPO_ROOT" rev-parse --is-bare-repository 2>/dev/null || true)
    [ "$bare" = "false" ] || fail "A bare repository cannot be updated by this script."
    top=$(git -C "$REPO_ROOT" rev-parse --show-toplevel 2>/dev/null || true)
    top=$(realpath -e -- "$top") || fail "Cannot resolve the git checkout root."
    [ "$top" = "$REPO_ROOT" ] || fail "update.sh must live at the git checkout root ($top)."
}

resolve_branch_and_upstream() {
    local branch upstream
    BRANCH=""
    UPSTREAM=""
    UPSTREAM_FALLBACK=0
    if ! branch=$(git -C "$REPO_ROOT" symbolic-ref --quiet --short HEAD); then
        BRANCH=DETACHED
        return 0
    fi
    validate_ref_name "$branch" || fail "Refusing unsafe branch name."
    BRANCH=$branch
    if upstream=$(git -C "$REPO_ROOT" rev-parse --abbrev-ref --symbolic-full-name '@{upstream}' 2>/dev/null); then
        UPSTREAM=$upstream
    elif [ "$branch" = "master" ] \
        && git -C "$REPO_ROOT" remote get-url origin >/dev/null 2>&1; then
        UPSTREAM=origin/master
        UPSTREAM_FALLBACK=1
    fi
    if [ -n "$UPSTREAM" ]; then
        validate_ref_name "$UPSTREAM" || fail "Refusing unsafe upstream ref."
    fi
}

# Validate the upstream commit only after an origin fetch (or when --no-pull
# explicitly uses existing local refs). A configured origin/master ref may
# not exist locally until fetch recreates it.
validate_upstream_commit() {
    if [ -z "$UPSTREAM" ]; then
        return 0
    fi
    if git -C "$REPO_ROOT" rev-parse --verify --quiet "${UPSTREAM}^{commit}" >/dev/null; then
        return 0
    fi
    # --no-pull must install or report the current checkout even when the
    # fallback origin/master ref was never fetched. Requiring that ref made
    # the documented no-fetch path fail with a message that mentions fetch.
    if [ "$NO_PULL" -eq 1 ]; then
        echo "[update] Upstream '$UPSTREAM' is not available locally; --no-pull continues without it."
        UPSTREAM=""
        UPSTREAM_FALLBACK=0
        return 0
    fi
    fail "Upstream '$UPSTREAM' does not resolve to a commit after fetch. The remote branch may be missing or the fetch did not update the tracking ref."
}

require_origin() {
    local url
    git -C "$REPO_ROOT" remote get-url origin >/dev/null 2>&1 \
        || fail "Remote 'origin' is not configured. This updater fast-forwards from origin and does not download release assets."
    url=$(git -C "$REPO_ROOT" remote get-url origin)
    case "$url" in
        ""|*$'\n'*|*$'\r'*|-*|ext::*|ext+*)
            fail "Refusing to fetch: origin URL is empty, unsafe, or contains a newline."
            ;;
    esac
}

fetch_origin() {
    local err hooks
    require_origin
    hooks=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-update-hooks.XXXXXX")
    CLEANUP_DIRS+=("$hooks")
    err=$(mktemp "${TMPDIR:-/tmp}/vpaint-update-fetch.XXXXXX")
    CLEANUP_FILES+=("$err")
    echo "[update] Fetching origin (no hook execution, no working-tree changes)."
    if command -v timeout >/dev/null 2>&1; then
        if ! GIT_TERMINAL_PROMPT=0 timeout --foreground 180 \
            git -C "$REPO_ROOT" -c core.hooksPath="$hooks" fetch --no-tags origin \
            >"$err" 2>&1; then
            redact_file "$err" >&2 || true
            fail "git fetch origin failed. The working tree was not modified."
        fi
    elif ! GIT_TERMINAL_PROMPT=0 \
        git -C "$REPO_ROOT" -c core.hooksPath="$hooks" fetch --no-tags origin \
        >"$err" 2>&1; then
        redact_file "$err" >&2 || true
        fail "git fetch origin failed. The working tree was not modified."
    fi
}

fast_forward() {
    local head upstream_sha hooks shallow
    [ "$BRANCH" != "DETACHED" ] || fail "Detached HEAD. Check out the branch to update. This updater will not create or reset a branch."
    [ -n "$UPSTREAM" ] || fail "Branch '$BRANCH' has no upstream. Set one with git branch -u origin/$BRANCH. For master, origin/master is used when it exists. Refusing to guess any other branch."
    if [ "$UPSTREAM_FALLBACK" -eq 1 ]; then
        echo "[update] Branch master has no upstream; using origin/master (not saved as upstream)."
    fi
    head=$(git -C "$REPO_ROOT" rev-parse HEAD)
    upstream_sha=$(git -C "$REPO_ROOT" rev-parse "${UPSTREAM}^{commit}")
    if [ "$head" = "$upstream_sha" ]; then
        echo "[update] $BRANCH already matches $UPSTREAM."
        return 0
    fi
    if git -C "$REPO_ROOT" merge-base --is-ancestor "$UPSTREAM" HEAD; then
        echo "[update] $BRANCH is ahead of $UPSTREAM; local commits are left in place."
        return 0
    fi
    if ! git -C "$REPO_ROOT" merge-base --is-ancestor HEAD "$UPSTREAM"; then
        fail "Branch '$BRANCH' has diverged from $UPSTREAM. Refusing to merge, rebase, or reset."
    fi
    require_clean_worktree
    hooks=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-update-hooks.XXXXXX")
    CLEANUP_DIRS+=("$hooks")
    echo "[update] Fast-forwarding $BRANCH to $UPSTREAM."
    if ! git -C "$REPO_ROOT" -c core.hooksPath="$hooks" merge --ff-only --quiet "$UPSTREAM"; then
        shallow=$(git -C "$REPO_ROOT" rev-parse --is-shallow-repository 2>/dev/null || printf 'false')
        if [ "$shallow" = "true" ]; then
            echo "Note: this checkout is shallow. The updater will not run git fetch --unshallow." >&2
        fi
        fail "Fast-forward failed. The updater did not reset or discard commits."
    fi
    [ "$(git -C "$REPO_ROOT" rev-parse HEAD)" = "$upstream_sha" ] \
        || fail "Fast-forward did not land on upstream. Refusing to continue."
    require_clean_worktree
}

source_state() {
    local head upstream_sha
    SOURCE_STATE=no-upstream
    [ "$BRANCH" != "DETACHED" ] || {
        SOURCE_STATE=detached
        return 0
    }
    [ -n "$UPSTREAM" ] || return 0
    head=$(git -C "$REPO_ROOT" rev-parse HEAD)
    upstream_sha=$(git -C "$REPO_ROOT" rev-parse "${UPSTREAM}^{commit}")
    UPSTREAM_COMMIT=$upstream_sha
    if [ "$head" = "$upstream_sha" ]; then
        SOURCE_STATE=match
    elif git -C "$REPO_ROOT" merge-base --is-ancestor HEAD "$UPSTREAM"; then
        SOURCE_STATE=behind
    elif git -C "$REPO_ROOT" merge-base --is-ancestor "$UPSTREAM" HEAD; then
        SOURCE_STATE=ahead
    else
        SOURCE_STATE=diverged
    fi
}

prepare_lib_dir() {
    local path=$PREFIX
    local part
    assert_not_settings_path "$PREFIX"
    if [ -L "$PREFIX" ]; then
        fail "Refusing symlinked prefix: $PREFIX"
    fi
    if [ -e "$PREFIX" ] && [ ! -d "$PREFIX" ]; then
        fail "Prefix exists and is not a directory: $PREFIX"
    fi
    for part in lib "$APP_ID"; do
        path="$path/$part"
        assert_not_settings_path "$path"
        if [ -L "$path" ]; then
            fail "Refusing symlinked path component: $path"
        fi
        if [ -e "$path" ] && [ ! -d "$path" ]; then
            fail "Expected a directory: $path"
        fi
    done
    mkdir -p -- "$PREFIX/lib/$APP_ID"
    [ "$(realpath -e -- "$PREFIX/lib/$APP_ID")" = "$PREFIX/lib/$APP_ID" ] \
        || fail "Install directory escaped the prefix."
}

acquire_lock() {
    prepare_lib_dir
    LOCK_DIR="$PREFIX/lib/$APP_ID/$LOCK_NAME"
    assert_not_settings_path "$LOCK_DIR"
    if [ -L "$LOCK_DIR" ]; then
        fail "Refusing to use a symlinked lock path."
    fi
    if [ -e "$LOCK_DIR" ] && [ ! -d "$LOCK_DIR" ]; then
        fail "Lock path exists and is not a directory: $LOCK_DIR"
    fi
    if ! mkdir -- "$LOCK_DIR" 2>/dev/null; then
        LOCK_DIR=""
        fail "Another update appears to be in progress. If no update is running, remove the empty directory $PREFIX/lib/$APP_ID/$LOCK_NAME and retry."
    fi
    LOCK_HELD=1
}

preflight_install_paths() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local marker="$PREFIX/lib/$APP_ID/$MARKER_NAME"
    local backup="$PREFIX/lib/$APP_ID/$BACKUP_NAME"
    local marker_backup="$PREFIX/lib/$APP_ID/$MARKER_BACKUP_NAME"
    local path
    for path in "$bin" "$marker" "$backup" "$marker_backup"; do
        assert_not_settings_path "$path"
        if [ -L "$path" ]; then
            fail "Refusing to follow a symlink at $path. Remove it manually; this updater will not write through it."
        fi
        if [ -e "$path" ] && [ ! -f "$path" ]; then
            fail "Refusing to replace a non-regular file: $path"
        fi
    done
}

backup_previous() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local marker="$PREFIX/lib/$APP_ID/$MARKER_NAME"
    local backup="$PREFIX/lib/$APP_ID/$BACKUP_NAME"
    local marker_backup="$PREFIX/lib/$APP_ID/$MARKER_BACKUP_NAME"
    BACKED_UP_BIN=0
    BACKED_UP_MARKER=0
    if is_regular_file "$bin"; then
        echo "[update] Backing up the previous binary."
        copy_regular_atomic "$bin" "$backup" 0755
        BACKED_UP_BIN=1
    elif [ ! -e "$bin" ]; then
        echo "[update] No previous binary to back up."
    fi
    if is_regular_file "$marker"; then
        copy_regular_atomic "$marker" "$marker_backup" 0644
        BACKED_UP_MARKER=1
    fi
}

restore_previous() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local marker="$PREFIX/lib/$APP_ID/$MARKER_NAME"
    local backup="$PREFIX/lib/$APP_ID/$BACKUP_NAME"
    local marker_backup="$PREFIX/lib/$APP_ID/$MARKER_BACKUP_NAME"
    if [ "$BACKED_UP_BIN" -eq 1 ]; then
        copy_regular_atomic "$backup" "$bin" 0755 \
            || fail "Install failed and restoring the previous binary also failed."
    fi
    if [ "$BACKED_UP_MARKER" -eq 1 ]; then
        copy_regular_atomic "$marker_backup" "$marker" 0644 \
            || fail "Install failed and restoring the install marker also failed."
    fi
}

run_installer() {
    local installer="$REPO_ROOT/install.sh"
    local resolved bin
    [ -f "$installer" ] && [ ! -L "$installer" ] && [ -x "$installer" ] \
        || fail "install.sh is missing or is not a regular executable. Refusing to download an installer."
    resolved=$(realpath -e -- "$installer") || fail "Cannot resolve install.sh."
    [ "$resolved" = "$installer" ] || fail "install.sh resolves outside the checkout. Refusing to run it."
    echo "[update] Building and installing with install.sh (locked Cargo, no sudo)."
    if ! PREFIX="$PREFIX" "$installer"; then
        echo "Error: install.sh failed. Attempting to restore the previous binary." >&2
        restore_previous || true
        if [ "$BACKED_UP_BIN" -eq 1 ]; then
            echo "Error: previous binary restored. The install marker was not advanced." >&2
        else
            echo "Error: there was no previous regular-file binary to restore. No install marker was written." >&2
        fi
        exit 1
    fi
    bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    if ! is_regular_file "$bin" || [ ! -x "$bin" ]; then
        echo "Error: install.sh did not leave a regular executable binary." >&2
        restore_previous || true
        exit 1
    fi
    [ "$(realpath -e -- "$bin")" = "$bin" ] || {
        echo "Error: installed binary escaped the prefix." >&2
        restore_previous || true
        exit 1
    }
}

launch_installed() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local resolved
    is_regular_file "$bin" && [ -x "$bin" ] \
        || fail "Refusing to launch: installed binary is missing or not a regular executable."
    resolved=$(realpath -e -- "$bin") || fail "Cannot resolve the installed binary."
    [ "$resolved" = "$bin" ] || fail "Refusing to launch a binary path outside the prefix."
    release_lock
    echo "[update] Starting $bin"
    exec "$bin"
}

report_check() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local head count sha status installed_commit installed_version
    head=$(git -C "$REPO_ROOT" rev-parse HEAD)
    count=$(worktree_change_count)
    load_marker "$PREFIX/lib/$APP_ID/$MARKER_NAME"
    source_state
    echo "limitation: git-source updater only; no GitHub release download (none are published)"
    echo "prefix: $PREFIX"
    echo "branch: $BRANCH"
    echo "source_version: $SOURCE_VERSION"
    echo "source_commit: $head"
    if [ -n "$UPSTREAM" ]; then
        echo "upstream: $UPSTREAM"
        echo "upstream_commit: ${UPSTREAM_COMMIT:-$(git -C "$REPO_ROOT" rev-parse "${UPSTREAM}^{commit}")}"
    else
        echo "upstream: none"
        echo "upstream_commit: none"
    fi
    echo "source_state: $SOURCE_STATE"
    if [ "$MARKER_VALID" -eq 1 ]; then
        installed_version=$MARKER_APP_VERSION
        installed_commit=$MARKER_COMMIT
    else
        installed_version=none
        installed_commit=none
    fi
    echo "installed_version: $installed_version"
    echo "installed_commit: $installed_commit"
    if [ "$count" = "0" ]; then
        echo "working_tree: clean"
    else
        echo "working_tree: dirty ($count non-ignored path(s); names not listed)"
    fi
    status=update-available
    if [ "$SOURCE_STATE" = "diverged" ]; then
        status=diverged
    elif [ "$MARKER_VALID" -ne 1 ] || ! is_regular_file "$bin"; then
        status=not-installed
    else
        sha=$(hash_regular_file "$bin" || true)
        if [ -z "$sha" ] || [ "$sha" != "$MARKER_SHA" ]; then
            status=update-available
        elif ! payload_is_complete; then
            status=update-available
        elif [ -n "$UPSTREAM" ] && [ "$installed_commit" = "${UPSTREAM_COMMIT:-}" ] \
            && [ "$SOURCE_STATE" != "ahead" ]; then
            status=up-to-date
        elif [ -z "$UPSTREAM" ] && [ "$installed_commit" = "$head" ]; then
            status=up-to-date
        elif [ "$SOURCE_STATE" = "ahead" ] && [ "$installed_commit" = "$head" ]; then
            status=ahead
        else
            status=update-available
        fi
    fi
    echo "status: $status"
}

do_rollback() {
    local bin="$PREFIX/lib/$APP_ID/$BIN_NAME"
    local marker="$PREFIX/lib/$APP_ID/$MARKER_NAME"
    local backup="$PREFIX/lib/$APP_ID/$BACKUP_NAME"
    local marker_backup="$PREFIX/lib/$APP_ID/$MARKER_BACKUP_NAME"
    local backup_sha
    acquire_lock
    for path in "$bin" "$backup" "$marker" "$marker_backup"; do
        assert_not_settings_path "$path"
        if [ -L "$path" ]; then
            fail "Refusing to follow a symlink during rollback: $path"
        fi
    done
    is_regular_file "$backup" || fail "No regular-file backup to restore ($backup)."
    if [ -e "$bin" ] && [ ! -f "$bin" ]; then
        fail "Installed binary path exists and is not a regular file."
    fi
    if is_regular_file "$marker_backup"; then
        load_marker "$marker_backup"
        [ "$MARKER_VALID" -eq 1 ] \
            || fail "The previous install marker is invalid; refusing to restore an unverified backup."
        backup_sha=$(hash_regular_file "$backup") \
            || fail "Cannot hash the previous binary backup."
        [ "$backup_sha" = "$MARKER_SHA" ] \
            || fail "The previous binary does not match the checksum in the previous install marker; refusing rollback."
    fi
    echo "[update] Restoring the previous binary."
    copy_regular_atomic "$backup" "$bin" 0755
    if is_regular_file "$marker_backup"; then
        copy_regular_atomic "$marker_backup" "$marker" 0644
    elif [ -L "$marker" ]; then
        fail "Rollback restored the binary, but the install marker is a symlink. Refusing to follow it."
    elif [ -e "$marker" ]; then
        rm -f -- "$marker"
        echo "[update] Removed the current install marker because no regular-file marker backup exists."
    fi
    is_regular_file "$bin" || fail "Rollback did not leave a regular file."
    release_lock
    echo "status: rolled-back"
    echo "[update] Previous binary restored. Settings were not modified."
}

do_update() {
    local installer_needed=1
    acquire_lock
    preflight_install_paths
    refuse_install_tree
    if [ "$FORCE" -eq 0 ] && install_is_current; then
        installer_needed=0
    fi
    if [ "$installer_needed" -eq 0 ]; then
        release_lock
        echo "status: up-to-date"
        echo "[update] Already up to date ($SOURCE_VERSION, $(git -C "$REPO_ROOT" rev-parse --short=12 HEAD))."
        echo "[update] Settings were not modified. Use --force to rebuild anyway."
        return 0
    fi
    backup_previous
    run_installer
    RESTORE_ON_FAIL=1
    echo "[update] Recording the installed commit."
    write_marker
    RESTORE_ON_FAIL=0
    release_lock
    echo "status: updated"
    echo "[update] Updated to $SOURCE_VERSION ($(git -C "$REPO_ROOT" rev-parse HEAD))."
    if [ "$BACKED_UP_BIN" -eq 1 ]; then
        echo "[update] Previous binary kept at $PREFIX/lib/$APP_ID/$BACKUP_NAME"
    fi
    echo "[update] Settings were not modified."
}

validate_prefix() {
    local prefix_input=$1
    case "$prefix_input" in
        "~")
            [ -n "${HOME:-}" ] || usage_error "Cannot expand ~ without HOME."
            prefix_input=$HOME
            ;;
        "~/"*)
            [ -n "${HOME:-}" ] || usage_error "Cannot expand ~ without HOME."
            prefix_input="$HOME/${prefix_input#"~/"}"
            ;;
    esac
    case "$prefix_input" in
        ""|*$'\n'*|*$'\r'*) usage_error "Invalid installation prefix." ;;
    esac
    # Check the user-supplied entry before realpath resolves it; otherwise a
    # symlinked prefix silently passes as its target directory.
    if [ -L "$prefix_input" ]; then
        usage_error "Invalid installation prefix (symlink): '$prefix_input'."
    fi
    require_tool realpath
    PREFIX=$(realpath -m -- "$prefix_input") || usage_error "Invalid installation prefix."
    case "$PREFIX" in
        ""|"/") usage_error "Invalid installation prefix (empty or root directory): '$PREFIX'." ;;
        *$'\n'*|*$'\r'*) usage_error "Invalid installation prefix." ;;
    esac
    assert_not_settings_path "$PREFIX"
    if [ -L "$PREFIX" ]; then
        usage_error "Invalid installation prefix (symlink): '$PREFIX'."
    fi
    if [ -e "$PREFIX" ] && [ ! -d "$PREFIX" ]; then
        usage_error "Invalid installation prefix (not a directory): '$PREFIX'."
    fi
}

CHECK=0
NO_PULL=0
FORCE=0
ROLLBACK=0
RUN=0
CLI_PREFIX_SET=0
PREFIX_FROM_CLI=""

while [ $# -gt 0 ]; do
    case "$1" in
        --help|-h)
            usage
            exit 0
            ;;
        --check) CHECK=1 ;;
        --no-pull) NO_PULL=1 ;;
        --force) FORCE=1 ;;
        --rollback) ROLLBACK=1 ;;
        --run) RUN=1 ;;
        --prefix)
            [ $# -ge 2 ] || usage_error "--prefix requires a directory."
            shift
            case "$1" in
                ""|-*) usage_error "--prefix requires a non-empty directory." ;;
            esac
            [ "$CLI_PREFIX_SET" -eq 0 ] || usage_error "--prefix specified more than once."
            PREFIX_FROM_CLI=$1
            CLI_PREFIX_SET=1
            ;;
        --prefix=*)
            PREFIX_FROM_CLI=${1#--prefix=}
            case "$PREFIX_FROM_CLI" in
                ""|-*) usage_error "--prefix requires a non-empty directory." ;;
            esac
            [ "$CLI_PREFIX_SET" -eq 0 ] || usage_error "--prefix specified more than once."
            CLI_PREFIX_SET=1
            ;;
        *)
            echo "Error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

if [ "$ROLLBACK" -eq 1 ] && { [ "$CHECK" -eq 1 ] || [ "$FORCE" -eq 1 ] || [ "$NO_PULL" -eq 1 ]; }; then
    usage_error "--rollback cannot be combined with --check, --force, or --no-pull."
fi
if [ "$CHECK" -eq 1 ] && [ "$FORCE" -eq 1 ]; then
    usage_error "--check cannot be combined with --force."
fi
if [ "$CHECK" -eq 1 ] && [ "$RUN" -eq 1 ]; then
    usage_error "--check cannot be combined with --run."
fi

if [ "${EUID:-1}" -eq 0 ]; then
    fail "Refusing to run as root. Vulkan Paint installs user-local; do not use sudo."
fi

if [ "$CLI_PREFIX_SET" -eq 1 ]; then
    validate_prefix "$PREFIX_FROM_CLI"
elif [ -z "${PREFIX:-}" ]; then
    [ -n "${HOME:-}" ] || usage_error "HOME is not set; pass --prefix."
    validate_prefix "$HOME/.local"
else
    validate_prefix "$PREFIX"
fi

resolve_repo_root
echo "[update] Prefix: $PREFIX"
require_tool cmp
require_tool mktemp
require_tool sha256sum
capture_running_updater

if [ "$ROLLBACK" -eq 1 ]; then
    do_rollback
    if [ "$RUN" -eq 1 ]; then
        launch_installed
    fi
    exit 0
fi

# A clean checkout's update.sh is the one that should classify and install.
# Skip this when the tree is dirty so an uncommitted updater cannot run.
if [ "$CHECK" -eq 1 ] && [ "$(worktree_change_count)" = "0" ]; then
    reexec_checkout_updater same
fi

read_source_version

if [ "$CHECK" -eq 1 ]; then
    if [ "$NO_PULL" -eq 0 ]; then
        fetch_origin
    fi
    resolve_branch_and_upstream
    validate_upstream_commit
    report_check
    exit 0
fi

resolve_branch_and_upstream
if [ "$NO_PULL" -eq 0 ]; then
    require_clean_worktree
    reexec_checkout_updater same
    fetch_origin
    resolve_branch_and_upstream
    validate_upstream_commit
    fast_forward
else
    [ "$BRANCH" != "DETACHED" ] || fail "Detached HEAD. --no-pull can install a branch checkout only; check out a branch first."
    validate_upstream_commit
    require_clean_worktree
fi

reexec_checkout_updater no-pull
do_update
if [ "$RUN" -eq 1 ]; then
    launch_installed
fi
