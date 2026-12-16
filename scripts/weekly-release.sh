#!/bin/sh
# Weekly release of dependency updates (.github/workflows/weekly-release.yml).
#
#   scripts/weekly-release.sh plan              next version, or why none (exit 3)
#   scripts/weekly-release.sh prepare <x.y.z>   write version and changelog into the tree
#   scripts/weekly-release.sh run               plan, prepare, pull request, CI, merge, tag, Release
#   scripts/weekly-release.sh trial             the pull request and CI steps on a branch that is never merged
#
# plan names a version only when every commit on main since the last release
# tag is a merged pull request that Dependabot opened and alone committed to
# (a merge of main into its branch aside),
# the commits change nothing but dependency manifests, lockfiles and workflow
# files, and at least one lockfile changed. Anything else is left to the
# maintainer. run and trial need gh with a token that may write contents, pull
# requests and actions, and git set up to push; run also needs TAG_REMOTE, a
# remote that may create release tags.
set -euf

API='repos/{owner}/{repo}'

die() {
	echo "weekly-release.sh: $*" >&2
	exit 1
}

skip() {
	echo "weekly-release.sh: no release: $*" >&2
	exit 3
}

workspace_version() {
	sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml
}

# Exits 3 with the reason unless $1..$2 holds only Dependabot's updates.
only_updates() {
	commits=$(git rev-list "$1..$2") || die "cannot list $1..$2"
	[ -n "$commits" ] || skip "nothing merged since $1"
	for c in $commits; do
		prs=$(gh api "$API/commits/$c/pulls" --jq '[.[] | select(.merged_at != null) | "\(.number) \(.user.login)"] | join(",")') || die "cannot read the pull request of $c"
		case $prs in *,* | "") skip "$c is not one merged pull request" ;; esac
		[ "${prs#* }" = "dependabot[bot]" ] || skip "$c is not a merged Dependabot pull request"
		authors=$(gh api "$API/pulls/${prs%% *}/commits" --paginate --jq '.[] | select(.parents | length < 2) | .author.login // "unknown"') || die "cannot read the commits of #${prs%% *}"
		authors=$(printf '%s\n' "$authors" | sort -u | tr '\n' ' ')
		[ "$authors" = "dependabot[bot] " ] || skip "#${prs%% *} has commits by $authors"
	done
	files=$(git diff --name-only "$1" "$2") || die "cannot compare $1 and $2"
	other=$(printf '%s\n' "$files" | grep -Ev '^(Cargo\.lock|Cargo\.toml|crates/[^/]+/Cargo\.toml|web/package\.json|web/package-lock\.json|\.github/workflows/[^/]+\.yml)$' || true)
	[ -z "$other" ] || skip "changes outside manifests, lockfiles and workflows: $(printf '%s' "$other" | tr '\n' ' ')"
	printf '%s\n' "$files" | grep -Eq '^(Cargo\.lock|web/package-lock\.json)$' || skip "no lockfile changed, so the binary is the same"
}

last_release() {
	git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-*' origin/main || die "no release tag on main"
}

next_patch() {
	case $1 in
	*[!0-9.]* | *.*.*.* | .* | *. | *..*) die "cannot read the version $1" ;;
	*.*.*) echo "${1%.*}.$((${1##*.} + 1))" ;;
	*) die "cannot read the version $1" ;;
	esac
}

plan() {
	last=$(last_release)
	current=$(workspace_version)
	# Not a skip: a version without its tag is a release that stopped half way.
	[ "v$current" = "$last" ] || die "the workspace version $current is not the last release $last"
	only_updates "$last" origin/main
	next_patch "$current"
}

replace() {
	sed "$2" "$1" >"$1.tmp"
	mv "$1.tmp" "$1"
}

set_version() {
	new=$1
	old=$(workspace_version)
	[ -n "$old" ] || die "no version in [workspace.package]"
	old_re=$(printf '%s' "$old" | sed 's/\./\\./g')
	replace Cargo.toml "/^\[workspace.package\]/,/^\[/s/^version = \"$old_re\"/version = \"$new\"/"
	set +f
	for f in crates/*/Cargo.toml; do
		replace "$f" "s/^\(kanjo-[a-z]* = { version = \)\"$old_re\"/\1\"$new\"/"
	done
	set -f
	cargo update --workspace --quiet
}

prepare() {
	[ $# -eq 1 ] || die "prepare needs a version"
	awk '/^## \[Unreleased\]/ { on = 1; next } on && /^## / { exit } on && NF { bad = 1 } END { exit bad }' CHANGELOG.md ||
		die "CHANGELOG.md has entries under Unreleased; this release is the maintainer's"
	set_version "$1"
	awk -v v="$new" -v d="$(date -u +%Y-%m-%d)" '
		{ print }
		/^## \[Unreleased\]/ {
			print ""
			print "## [" v "] - " d
			print ""
			print "### Changed"
			print ""
			print "- Dependency updates only; Kanjo behaves as in " old "."
		}' old="$old" CHANGELOG.md >CHANGELOG.md.tmp
	mv CHANGELOG.md.tmp CHANGELOG.md
}

# Commits the tree to $1, opens the pull request titled $2 and starts CI on the
# branch: the CI run of a pull request opened with a workflow token waits for a
# person's approval. Sets pr. From the push on, an exit closes the pull request
# and deletes the branch, until the caller clears the trap.
withdraw() {
	if [ -n "$pr" ]; then
		gh pr close "$pr" --delete-branch
	else
		git push --quiet origin --delete "$branch"
	fi
}

propose() {
	branch=$1
	pr=
	[ -z "$(git ls-remote --heads origin "$branch")" ] || die "$branch exists on origin; an earlier run stopped half way"
	git checkout --quiet -b "$branch"
	git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
		commit --quiet --all --message "$2"
	git push --quiet origin "$branch"
	trap withdraw EXIT
	url=$(gh pr create --base main --head "$1" --title "$2" --body "$3")
	pr=${url##*/}
	gh workflow run ci.yml --ref "$1"
}

run() {
	git fetch --quiet --tags origin main
	base=$(git rev-parse origin/main)
	[ "$(git rev-parse HEAD)" = "$base" ] || die "run from the head of main"
	version=$(plan) || {
		code=$?
		[ "$code" -eq 3 ] && exit 0
		exit "$code"
	}
	last=$(last_release)
	prepare "$version"
	propose "release/v$version" "Release $version: dependency updates" \
		"Opened by the Weekly release workflow: every commit since the last release is a Dependabot update. It sets the version and the changelog section; the tag and the release follow the merge."
	scripts/issue.sh land "$pr"
	trap - EXIT
	oid=$(gh pr view "$pr" --json mergeCommit --jq .mergeCommit.oid)
	parent=$(gh api "$API/commits/$oid" --jq '.parents[0].sha')
	# main may have moved while CI ran; whatever landed must pass the same test.
	# Then the tagged tree is the tested one plus updates that passed CI alone.
	git fetch --quiet origin main
	(only_updates "$last" "$parent") || die "main took something else during the release; $oid is not tagged, and tagging it is the maintainer's"
	# Pushed with the deploy key in TAG_REMOTE: the tag ruleset lets only
	# administrators and deploy keys create it, and a tag pushed with the
	# workflow token would not start the Release workflow.
	git push --quiet "${TAG_REMOTE:?}" "$oid:refs/tags/v$version"
	echo "v$version tagged at $oid; the Release workflow publishes it"
}

# Shows that a pull request opened with the workflow token can pass the required
# checks of main through the CI run this script starts. Merges and tags nothing.
trial() {
	git fetch --quiet --tags origin main
	set_version "$(next_patch "$(workspace_version)")"
	propose release/trial "Trial of the weekly release; closed unmerged" "Opened by scripts/weekly-release.sh trial. It is closed without a merge."
	tries=0
	until state=$(gh pr view "$pr" --json mergeStateStatus --jq .mergeStateStatus) && [ "$state" = CLEAN ]; do
		tries=$((tries + 1))
		[ "$tries" -le 240 ] || {
			gh pr view "$pr" --json statusCheckRollup --jq '.statusCheckRollup[] | "\(.workflowName // "")/\(.name // .context) \(.status // .state) \(.conclusion // "")"'
			die "#$pr is $state after two hours"
		}
		sleep 30
	done
	echo "#$pr could be merged: every required check passed"
}

cd "$(dirname "$0")/.."
cmd=${1:-}
[ $# -eq 0 ] || shift
case $cmd in
plan) plan ;;
prepare) prepare "$@" ;;
run) run ;;
trial) trial ;;
*)
	echo "usage: scripts/weekly-release.sh plan | prepare <x.y.z> | run | trial" >&2
	exit 2
	;;
esac
