#!/usr/bin/env bash
# Checks a change with the same steps as GitHub: .github/workflows/ci.yml calls
# this script once for each of them, except for audit, where it uses an action.
#
#   scripts/check.sh               all steps, and what became of them
#   scripts/check.sh --quick       only the steps that build nothing
#   scripts/check.sh clippy test   only these steps
#   scripts/check.sh --list        the names of the steps
#
# The first full run builds everything several times over, with and without the
# tests. That takes a while and some gigabytes in target/.

# shellcheck disable=SC2329 # the steps are called by their names

set -uo pipefail

cd "$(dirname "$0")/.." || exit 1

QUICK=(format dashes commits sdk audit)
SLOW=(fetch build clippy test)

# GitHub shows a line that starts with ::error:: on the page of the run.
complain() {
    if [ -n "${GITHUB_ACTIONS:-}" ]; then
        echo "::error::$1"
    else
        echo "✗ $1" >&2
    fi
    return 1
}

# For a step that cannot be tried here. It is no failure, but no "ok" either.
skip() {
    echo "$1"
    skipped=1
}

step_format() {
    cargo fmt --all --check
}

# Text in the app, comments and docs use plain hyphens, never em or en dashes.
EM_DASH="$(printf '\342\200\224')"
EN_DASH="$(printf '\342\200\223')"

# Every file that is or could be in a commit, so new ones as well. -I leaves out
# pictures, where the three bytes of a dash can occur by chance.
step_dashes() {
    git --no-pager grep -nIF --untracked -e "${EM_DASH}" -e "${EN_DASH}"
    case "$?" in
        0) complain "em or en dash found in a file; use a plain hyphen" ;;
        1) return 0 ;;
        *) complain "git cannot search the files" ;;
    esac
}

# The commits a branch adds to master. GitHub says which ones a pull request or
# a push brings, but for the first push of a branch it has no commit to start
# from. In a clone of a fork, upstream is the usual name for this repository.
step_commits() {
    local head base="" master found
    head="$(git rev-parse --quiet --verify "${HEAD_SHA:-HEAD}^{commit}")" ||
        { complain "there is no commit ${HEAD_SHA:-HEAD}"; return 1; }
    [ -z "${BASE_SHA:-}" ] || base="$(git rev-parse --quiet --verify "${BASE_SHA}^{commit}")"
    for master in refs/remotes/upstream/master refs/remotes/origin/master; do
        [ -z "${base}" ] || break
        git show-ref --quiet --verify "${master}" || continue
        base="$(git merge-base "${master}" "${head}")" || { complain "git finds no way from master to here"; return 1; }
    done
    if [ -z "${base}" ]; then
        # GitHub fetches everything, so there it is a mistake.
        [ -z "${GITHUB_ACTIONS:-}" ] || { complain "there is no master to compare the commits with"; return 1; }
        skip "there is no master to compare the commits with"
        return
    fi
    found="$(git log -F --grep="${EM_DASH}" --grep="${EN_DASH}" --format='%h %s' "${base}..${head}" --)" ||
        { complain "git cannot list the commits"; return 1; }
    [ -z "${found}" ] && return 0
    echo "${found}"
    complain "em or en dash found in these commit messages; use a plain hyphen"
}

# The app is built for macOS 26 and needs the SDK of macOS 26 or newer.
# scripts/build-mac.sh stops for the same reason, and the number comes from
# there.
step_sdk() {
    local min sdk number='^[0-9]+(\.[0-9]+)*$'
    min="$(sed -n 's/^MIN_MACOS="\([0-9][0-9.]*\)"$/\1/p' scripts/build-mac.sh)"
    sdk="$(xcrun --sdk macosx --show-sdk-version)"
    echo "macOS SDK ${sdk}, deployment target ${min}"
    # So that something unexpected gets a message that says so.
    [[ "${min}" =~ ${number} ]] || { complain "MIN_MACOS not found in scripts/build-mac.sh"; return 1; }
    [[ "${sdk}" =~ ${number} ]] || { complain "unexpected macOS SDK version '${sdk}'"; return 1; }
    [ "${sdk%%.*}" -ge "${min%%.*}" ] ||
        complain "macOS SDK ${sdk} is older than the deployment target ${min}; Xcode ${min%%.*} or newer has a new enough one"
}

# Known vulnerabilities in the crates. The action on GitHub and this one both
# leave out what .cargo/audit.toml names.
step_audit() {
    if ! command -v cargo-audit > /dev/null; then
        skip "cargo-audit is not installed; cargo install --locked cargo-audit gets it"
        return
    fi
    cargo audit
}

# The crates of our Cargo.lock and those one build script asks for. The steps
# below stay offline and need them.
step_fetch() {
    scripts/fetch-crates.sh
}

# --locked holds every crate at the version in Cargo.lock, GPUI and its
# components among them. Everything is built without a network, the tests as
# well, so that a build script that gets something from elsewhere fails here
# and not on a release.
step_build() {
    scripts/without-network.sh cargo build --locked ${CI:+--verbose} &&
        scripts/without-network.sh cargo build --locked --bin ferrispass-cli ${CI:+--verbose}
}

step_clippy() {
    scripts/without-network.sh cargo clippy --locked --all-targets --all-features -- -D warnings
}

# The tests run with the network, because some talk to this Mac. cargo stays
# offline, also where a test calls it.
step_test() {
    scripts/without-network.sh cargo test --locked --no-run ${CI:+--verbose} &&
        CARGO_NET_OFFLINE=true cargo test --locked ${CI:+--verbose}
}

is_a_step() {
    local step
    for step in "${QUICK[@]}" "${SLOW[@]}"; do
        [ "${step}" = "$1" ] && return 0
    done
    return 1
}

steps=()
for word in "$@"; do
    case "${word}" in
        --list) printf '%s\n' "${QUICK[@]}" "${SLOW[@]}"; exit 0 ;;
        --quick) steps+=("${QUICK[@]}") ;;
        *)
            if ! is_a_step "${word}"; then
                echo "there is no step '${word}'; scripts/check.sh --list names them" >&2
                exit 2
            fi
            steps+=("${word}")
            ;;
    esac
done
[ "$#" -gt 0 ] || steps=("${QUICK[@]}" "${SLOW[@]}")

summary=""
failed=0
for step in "${steps[@]}"; do
    [ "${#steps[@]}" -eq 1 ] || printf '\n== %s\n' "${step}"
    began="${SECONDS}"
    skipped=0
    if ! "step_${step}"; then
        result="FAILED"
        failed=1
    elif [ "${skipped}" = 1 ]; then
        result="skipped"
    else
        result="ok"
    fi
    summary+="$(printf '%-8s %-8s %5d s' "${step}" "${result}" "$((SECONDS - began))")"$'\n'
    # What does not build gives the same errors again in every later step.
    if [ "${result}" = FAILED ] && { [ "${step}" = fetch ] || [ "${step}" = build ]; }; then
        break
    fi
done
[ "${#steps[@]}" -eq 1 ] || printf '\n%s' "${summary}"
exit "${failed}"
